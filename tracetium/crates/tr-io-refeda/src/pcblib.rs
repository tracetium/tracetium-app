//! PcbLib / IntLib footprint reader (R5, clean room). A PcbLib is a compound file with one storage per footprint
//! (`<name>/Data`, `<name>/Parameters`, …) and `Library/Data` holding the layer stack (same keys as a PcbDoc's
//! `Board6`). A footprint's `Data` stream is `u32 len | u8 len | name` followed by the footprint's primitives as
//! type-tagged records in exactly the framing of the PcbDoc per-kind streams (1 arc, 2 pad = 6 blocks, 3 via,
//! 4 track, 5 text = 2 blocks, 6 fill, 11 region, 12 3D body) – checked on every footprint of the corpus library.
//! The reader regroups the records per kind into an in-memory PcbDoc and decodes it with the PcbDoc reader, so the
//! two readers cannot disagree. An IntLib stores its PcbLib(s) as `PCBLib/<n>.pcblib` streams: one marker byte (2)
//! followed by a zlib stream.
use crate::library_name::is_taken;
use crate::pcblib_model::{stated_height, StatedHeight};
use crate::records::parse_props;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use tr_model::units::Coord;
use tr_model::Board;

#[path = "pcblib_make.rs"]
mod make;
pub use make::{make_pcblib, make_pcblib_of, MadeLibrary};

/// One footprint of a library: name, description / height from its parameters, primitives as a board (no
/// component – everything free, footprint origin = board origin).
#[derive(Debug, Clone)]
pub struct LibFootprint {
    pub name: String,
    pub description: String,
    pub height: Coord,
    pub board: Board,
    /// Record kinds the reader does not decode (kind → count).
    pub skipped: BTreeMap<u8, usize>,
    /// Storage of the footprint in the library file (e.g. `/R0603`) – where [`write_pcblib_footprint`] puts it back.
    pub storage: String,
    /// The footprint's records as an in-memory PcbDoc (what `board` was decoded from) – kept with a component
    /// placed from this footprint so the PcbDoc writer can store it with these records (QUEUE Q-044).
    pub pcbdoc: std::sync::Arc<Vec<u8>>,
    /// 3D bodies of `board` that cannot be placed on a board with the footprint (see [`unplaceable_bodies`]).
    pub unplaceable: std::collections::BTreeSet<tr_model::BodyId>,
    /// The records handed out by [`LibFootprint::placed`] (library name, records): every part placed from this
    /// footprint shares one copy (the embedded models of its 3D bodies are in there).
    records: std::sync::OnceLock<(String, std::sync::Arc<tr_model::FootprintRecords>)>,
}

/// The 3D bodies of a footprint (`board` + `map` as read from `pcbdoc`, the footprint's in-memory PcbDoc) that a
/// board file cannot take over with a placed component (QUEUE Q-096 phase 5): a body whose record has no
/// `MODEL.2D.X` / `MODEL.2D.Y` keys and is not an older-form body the writer turns into the board form
/// ([`old_form_body`]: arc vertices, a cavity, a projection or a second contour are not measured), and a STEP body
/// whose model is not embedded in the library.
pub(crate) fn unplaceable_bodies(
    pcbdoc: &[u8],
    board: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<std::collections::BTreeSet<tr_model::BodyId>> {
    let mut out = std::collections::BTreeSet::new();
    if board.bodies().is_empty() {
        return Ok(out);
    }
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(pcbdoc))
        .map_err(|e| err(format!("not a compound file: {e}")))?;
    let data = stream(&mut c, "/ComponentBodies6/Data").unwrap_or_default();
    let recs = kind_records(&data)?;
    let embedded: std::collections::BTreeSet<String> = board
        .embedded_models()
        .iter()
        .filter(|m| m.stream.is_some())
        .map(|m| m.id.clone())
        .collect();
    for b in board.bodies().iter() {
        let rec = map
            .recs
            .get(&tr_model::ObjectId::from(b.id).0)
            .and_then(|(_, ix)| recs.get(*ix));
        let ok = rec.is_some_and(|r| {
            let Some(pl) = u32_at(r, 5 + 18) else {
                return false;
            };
            let p = parse_props(r.get(5 + 22..5 + 22 + pl).unwrap_or(&[]));
            (p.get("MODEL.2D.X").is_some()
                && p.get("MODEL.2D.Y").is_some()
                && match &b.model {
                    tr_model::BodyModel::Step { model_id } => embedded.contains(model_id),
                    tr_model::BodyModel::Extruded => true,
                })
                || (old_form_body(r) && b.model == tr_model::BodyModel::Extruded)
        });
        if !ok {
            out.insert(b.id);
        }
    }
    Ok(out)
}

/// A library 3D body record (`type | len | head 18 | u32 pl | props | ring`) in the OLDER form that a board takes over
/// in the board form (QUEUE Q-154 part 1, RefEDA session Item 6i): no `MODEL*` keys, `KIND=0`, an outline of
/// `MAINCONTOURVERTEXCOUNT` straight vertices (`KIND<n>=0`), no `CAVITYHEIGHT`, `BODYPROJECTION` 0 and ONE vertex
/// ring that ends the record. Arc vertices (their polygonized plain ring), a cavity, a projection and a second
/// contour are not measured → such a body stays unplaceable.
pub(crate) fn old_form_body(r: &[u8]) -> bool {
    let Some(pl) = u32_at(r, 5 + 18) else {
        return false;
    };
    let Some(text) = r.get(5 + 22..5 + 22 + pl) else {
        return false;
    };
    let p = parse_props(text);
    let Some(n) = p.get_i64("MAINCONTOURVERTEXCOUNT").filter(|n| *n >= 3) else {
        return false;
    };
    let ring = 5 + 22 + pl;
    let one_ring = u32_at(r, ring).is_some_and(|m| m >= 3 && r.len() == ring + 4 + m * 16);
    !p.0.iter()
        .any(|(k, _)| k.to_ascii_uppercase().starts_with("MODEL"))
        && p.get("KIND").map(str::trim) == Some("0")
        && p.get("CAVITYHEIGHT").is_none()
        && p.get("BODYPROJECTION").is_none_or(|v| v.trim() == "0")
        && (0..n).all(|k| match p.get(&format!("KIND{k}")).map(str::trim) {
            Some("0") => true,
            // an arc vertex (RefEDA session Item 6i, Q-321): the ring already holds it polygonized
            Some("1") => p.get(&format!("R{k}")).is_some_and(|r| len_of_text(r) > 0),
            _ => false,
        })
        && one_ring
}

fn len_of_text(s: &str) -> i64 {
    let t = s.trim().trim_end_matches("mil");
    t.parse::<f64>()
        .map(|v| (v * 10_000.0).round() as i64)
        .unwrap_or(0)
}

/// The inner points of the polygon a 3D body's ring holds for an arc vertex (RefEDA session Item 6i, MEASURED on
/// one body: 4 arcs of r 24.5521 mil, 90°, `ARCRESOLUTION=0.5mil` → 4 points each): the arc from `sa` to `ea`
/// (degrees, counter-clockwise, centre `c`, radius `r`, file units) cut into `n` equal steps; a point at the middle
/// angle of each step on radius `r / cos(step / 2)` (the polygon touches the arc from outside), `n` the smallest
/// with `r · (1 / cos(step / 2) − 1) ≤ res`. The ring also holds the arc's start and end point. UNVERIFIED: whether
/// RefEDA's limit is this outer distance or the chord's sagitta (the same `n` on the measured body).
pub(crate) fn arc_ring_points(
    c: (f64, f64),
    r: f64,
    sa: f64,
    ea: f64,
    res: f64,
) -> Vec<(f64, f64)> {
    let sweep = {
        let d = (ea - sa).rem_euclid(360.0);
        if d == 0.0 {
            360.0
        } else {
            d
        }
    }
    .to_radians();
    let mut n = 1usize;
    while n < 360 && r * (1.0 / (sweep / (2.0 * n as f64)).cos() - 1.0) > res.max(1.0) {
        n += 1;
    }
    let step = sweep / n as f64;
    let rr = r / (step / 2.0).cos();
    (0..n)
        .map(|k| {
            let a = sa.to_radians() + step * (k as f64 + 0.5);
            (c.0 + rr * a.cos(), c.1 + rr * a.sin())
        })
        .collect()
}

/// The packed data of the embedded model `model_id` in the library records kept with a component placed from a
/// library ([`tr_model::FootprintRecords`], format `refeda-pcbdoc`) – what a board file holds as `Models/<n>`
/// once the board is saved. `None`: other records, or the footprint has no such model.
pub fn footprint_model_raw(
    records: &tr_model::FootprintRecords,
    model_id: &str,
) -> Option<Vec<u8>> {
    if records.format != "refeda-pcbdoc" {
        return None;
    }
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(records.data.as_slice())).ok()?;
    let d = stream(&mut c, "/Models/Data")?;
    let mut i = 0usize;
    let mut k = 0usize;
    while let Some(n) = u32_at(&d, i) {
        let r = d.get(i + 4..i + 4 + n)?;
        if parse_props(r).get("ID") == Some(model_id) {
            if let Some(s) = stream(&mut c, &format!("/Models/{k}")) {
                return Some(s);
            }
        }
        i += 4 + n;
        k += 1;
    }
    None
}

impl LibFootprint {
    /// The footprint ready to be placed on a board: a component at the origin (top side, rotation 0, footprint
    /// name and height set, `library` = the library's name) and its primitives, vias and 3D bodies included
    /// (QUEUE Q-096 phase 5). `left_out` = the 3D bodies a board file cannot take over ([`unplaceable_bodies`]).
    pub fn placed(&self, library: &str) -> PlacedFootprint {
        let b = &self.board;
        macro_rules! all {
            ($s:ident) => {
                b.$s().iter().cloned().collect()
            };
        }
        let mut parts = tr_model::ComponentParts {
            hand_placed: Default::default(),
            pads: all!(pads),
            tracks: all!(tracks),
            arcs: all!(arcs),
            fills: all!(fills),
            regions: all!(regions),
            texts: all!(texts),
            bodies: b
                .bodies()
                .iter()
                .filter(|x| !self.unplaceable.contains(&x.id))
                .cloned()
                .collect(),
            vias: all!(vias),
            copper: b.copper_count(),
        };
        // a union of the library file is not a union of the board: a placed track or arc belongs to none (the
        // board file gets them that way; Q-148: the editor kept the library's index until the next reopen, where
        // it could name an unrelated union of the board)
        for t in &mut parts.tracks {
            t.union_index = 0;
        }
        for a in &mut parts.arcs {
            a.union_index = 0;
        }
        // a throw-away board gives a component with every field at its default
        let mut tb = tr_model::BoardBuilder::new(2, 0);
        let id = tb.add_component(
            "",
            &self.name,
            tr_model::Point::ORIGIN,
            0.0,
            tr_model::Side::Top,
        );
        let mut component = tb.build().component(id).cloned().expect("just added");
        component.id = tr_model::ComponentId(u64::MAX);
        component.library = library.to_string();
        component.height = self.height;
        let fresh = || {
            std::sync::Arc::new(tr_model::FootprintRecords {
                library: library.to_string(),
                name: self.name.clone(),
                format: "refeda-pcbdoc".into(),
                data: self.pcbdoc.as_ref().clone(),
            })
        };
        let (lib, shared) = self.records.get_or_init(|| (library.to_string(), fresh()));
        let records = if lib == library {
            shared.clone()
        } else {
            fresh()
        };
        PlacedFootprint {
            component,
            parts,
            records,
            left_out: self.unplaceable.len(),
        }
    }
}

/// See [`LibFootprint::placed`].
#[derive(Debug, Clone)]
pub struct PlacedFootprint {
    pub component: tr_model::Component,
    pub parts: tr_model::ComponentParts,
    pub records: std::sync::Arc<tr_model::FootprintRecords>,
    pub left_out: usize,
}

fn err(m: impl Into<String>) -> crate::Error {
    crate::Error::Format(m.into())
}

fn stream(c: &mut cfb::CompoundFile<std::io::Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

/// [`stream`]; a stream that is there but cannot be read (a damaged sector chain) goes to `notes`.
fn stream_noted(
    c: &mut cfb::CompoundFile<std::io::Cursor<&[u8]>>,
    name: &str,
    notes: &mut Vec<String>,
) -> Option<Vec<u8>> {
    let d = stream(c, name);
    if d.is_none() && c.is_stream(name) {
        notes.push(format!("{name}: cannot be read"));
    }
    d
}

/// A stream that is known to be in the file: an error when it cannot be read, so that nothing is taken as empty.
fn listed_stream(
    c: &mut cfb::CompoundFile<std::io::Cursor<&[u8]>>,
    name: &str,
) -> crate::Result<Vec<u8>> {
    stream(c, name).ok_or_else(|| err(format!("{name}: cannot be read")))
}

pub(crate) fn u32_at(b: &[u8], o: usize) -> Option<usize> {
    b.get(o..o + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
}

/// End of the name a footprint's `Data` stream starts with (`u32 len | u8 len | name`), and whether its two lengths
/// agree. A name that runs past the stream is an error: no record can be found behind it.
fn name_end(d: &[u8]) -> crate::Result<(usize, bool)> {
    let n = u32_at(d, 0).ok_or_else(|| err("footprint data too short"))?;
    let end = 4 + n;
    let name = d
        .get(4..end)
        .ok_or_else(|| err("the footprint name runs past the end of its data"))?;
    // the second length is one byte: a longer name leaves its low bits there
    let agree = match name.split_first() {
        Some((&len, text)) => len == text.len() as u8,
        None => d.len() == end,
    };
    Ok((end, agree))
}

/// Per-kind record bytes (framing kept) and skipped kinds of one footprint.
type Split = (String, BTreeMap<u8, Vec<u8>>, BTreeMap<u8, usize>);

/// Split a footprint `Data` stream into per-kind record bytes (framing kept). Returns (name, kind → bytes, skipped).
fn split_records(d: &[u8]) -> crate::Result<Split> {
    let (head, _) = name_end(d)?;
    let name: String = d
        .get(5..head)
        .unwrap_or(&[])
        .iter()
        .map(|&c| c as char)
        .collect();
    let mut i = head;
    let mut by: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    let mut skipped = BTreeMap::new();
    while i < d.len() {
        let t = d[i];
        let blocks = match t {
            2 => 6,
            5 => 2,
            _ => 1,
        };
        let s = i;
        i += 1;
        for _ in 0..blocks {
            let l =
                u32_at(d, i).ok_or_else(|| err(format!("{name}: truncated record of kind {t}")))?;
            i += 4 + l;
        }
        if i > d.len() {
            return Err(err(format!(
                "{name}: record of kind {t} runs past the stream"
            )));
        }
        match t {
            1 | 2 | 3 | 4 | 5 | 6 | 11 | 12 => by.entry(t).or_default().extend_from_slice(&d[s..i]),
            _ => *skipped.entry(t).or_insert(0) += 1,
        }
    }
    Ok((name, by, skipped))
}

/// Stream of the in-memory PcbDoc that holds the records of `kind`.
fn kind_stream(kind: u8) -> &'static str {
    match kind {
        1 => "/Arcs6/Data",
        2 => "/Pads6/Data",
        3 => "/Vias6/Data",
        4 => "/Tracks6/Data",
        5 => "/Texts6/Data",
        6 => "/Fills6/Data",
        11 => "/Regions6/Data",
        _ => "/ComponentBodies6/Data",
    }
}

/// The kind byte of the records in a stream of the in-memory PcbDoc (0: not a record of a footprint).
fn kind_of(rec: crate::pcbdoc::Rec) -> u8 {
    use crate::pcbdoc::Rec;
    match rec {
        Rec::Arcs => 1,
        Rec::Pads => 2,
        Rec::Vias => 3,
        Rec::Tracks => 4,
        Rec::Texts => 5,
        Rec::Fills => 6,
        Rec::Regions => 11,
        Rec::Bodies => 12,
        Rec::Components => 0,
    }
}

/// A footprint's `Data` stream as an in-memory PcbDoc (records regrouped per kind, the library stack as `Board6`):
/// (footprint name, compound-file bytes, skipped kinds).
fn footprint_pcbdoc(
    lib: &[u8],
    data: &[u8],
    models: &LibModels,
) -> crate::Result<(String, Vec<u8>, BTreeMap<u8, usize>)> {
    let (name, by, skipped) = split_records(data)?;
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
    put("/Board6/Data", lib)?;
    for (t, d) in &by {
        put(kind_stream(*t), d)?;
    }
    // the embedded models the footprint's 3D bodies name, in the form a board keeps them: `Models/Data` records,
    // `Models/<record index>` streams, `Models/Header` = the record count (QUEUE Q-096 phase 5)
    let mut wanted: Vec<String> = Vec::new();
    for r in kind_records(by.get(&12).map_or(&[][..], |d| d.as_slice()))? {
        let Some(pl) = u32_at(r, 5 + 18) else {
            continue;
        };
        let p = parse_props(r.get(5 + 22..5 + 22 + pl).unwrap_or(&[]));
        if let Some(id) = p.get("MODELID").filter(|id| !id.is_empty()) {
            if !wanted.iter().any(|w| w == id) {
                wanted.push(id.to_string());
            }
        }
    }
    let mine: Vec<&LibModel> = models.0.iter().filter(|m| wanted.contains(&m.id)).collect();
    if !mine.is_empty() {
        let mut d = Vec::new();
        for m in &mine {
            d.extend((m.record.len() as u32).to_le_bytes());
            d.extend_from_slice(&m.record);
        }
        put("/Models/Data", &d)?;
        put("/Models/Header", &(mine.len() as u32).to_le_bytes())?;
        for (k, m) in mine.iter().enumerate() {
            if let Some(s) = &m.stream {
                put(&format!("/Models/{k}"), s)?;
            }
        }
    }
    mem.flush()?;
    Ok((name, mem.into_inner().into_inner(), skipped))
}

/// The document of [`footprint_pcbdoc`] with an empty stream for every kind of primitive the footprint does not hold
/// yet, as a board file has them all: without one the writer has nowhere to put the first pad, track or text.
fn with_primitive_streams(mem: Vec<u8>) -> crate::Result<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(mem))?;
    for t in [1u8, 2, 3, 4, 5, 6, 11] {
        let key = kind_stream(t);
        if c.exists(key) {
            continue;
        }
        if let Some((dir, _)) = key.rsplit_once('/') {
            c.create_storage_all(dir)?;
        }
        c.create_stream(key)?;
    }
    c.flush()?;
    Ok(c.into_inner().into_inner())
}

/// One embedded model of a library: its `Library/Models/Data` record (the text without the length prefix) and
/// its data stream `Library/Models/<record index>` (zlib STEP, as a board stores it – corpus: the same record keys
/// and byte-identical streams in libraries and boards).
struct LibModel {
    id: String,
    record: Vec<u8>,
    stream: Option<Vec<u8>>,
}

/// The embedded models of a library, in record order.
#[derive(Default)]
struct LibModels(Vec<LibModel>);

impl LibModels {
    /// `notes`: a message when the list ends inside a record or a stream cannot be read.
    fn read(
        c: &mut cfb::CompoundFile<std::io::Cursor<&[u8]>>,
        notes: &mut Vec<String>,
    ) -> LibModels {
        let d = stream_noted(c, "/Library/Models/Data", notes).unwrap_or_default();
        let mut out = Vec::new();
        let mut i = 0usize;
        while let Some(n) = u32_at(&d, i) {
            let Some(r) = d.get(i + 4..i + 4 + n) else {
                notes.push(format!(
                    "/Library/Models: record {} runs past the end, the 3D models from there on are missing",
                    out.len()
                ));
                break;
            };
            let k = out.len();
            out.push(LibModel {
                id: parse_props(r).get("ID").unwrap_or("").to_string(),
                record: r.to_vec(),
                stream: stream_noted(c, &format!("/Library/Models/{k}"), notes),
            });
            i += 4 + n;
        }
        LibModels(out)
    }
}

/// Records of a footprint `Data` stream in file order: (start, end, kind) after the name header.
/// (end of the name header, records as (start, end, kind)).
pub(crate) type Spans = (usize, Vec<(usize, usize, u8)>);

pub(crate) fn record_spans(d: &[u8]) -> crate::Result<Spans> {
    let (head, _) = name_end(d)?;
    let mut i = head;
    let mut out = Vec::new();
    while i < d.len() {
        let t = d[i];
        let blocks = match t {
            2 => 6,
            5 => 2,
            _ => 1,
        };
        let s = i;
        i += 1;
        for _ in 0..blocks {
            i += 4 + u32_at(d, i).ok_or_else(|| err("truncated footprint record"))?;
        }
        if i > d.len() {
            return Err(err("footprint record runs past the stream"));
        }
        out.push((s, i, t));
    }
    Ok((head, out))
}

/// Framed records of one per-kind stream (same framing as the footprint `Data` stream).
fn kind_records(d: &[u8]) -> crate::Result<Vec<&[u8]>> {
    let mut v = Vec::new();
    let mut i = 0usize;
    while i < d.len() {
        let blocks = match d[i] {
            2 => 6,
            5 => 2,
            _ => 1,
        };
        let s = i;
        i += 1;
        for _ in 0..blocks {
            i += 4 + u32_at(d, i).ok_or_else(|| err("truncated record"))?;
        }
        v.push(&d[s..i.min(d.len())]);
    }
    Ok(v)
}

/// PcbLib writer v1 (R5): save an edited footprint (`edited` = its board as the reader gave it, then moved / rotated,
/// added or deleted primitives – what the PcbDoc writer supports: pads, tracks, vias) into a copy of the library file.
/// The footprint is turned into the same in-memory PcbDoc the reader uses, the PcbDoc writer applies the edit there
/// (its own checks), and the records go back into the footprint's `Data` stream – survivors in their original order,
/// dropped ones left out, new ones at the end – with the footprint `Header` record count; every other stream is
/// copied byte for byte. Self-check: the written library reads back with the
/// edited footprint, else nothing is replaced.
pub fn write_pcblib_footprint(
    template: &[u8],
    fp: &LibFootprint,
    edited: &Board,
    path: &std::path::Path,
) -> crate::Result<()> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(template))
        .map_err(|e| err(format!("not a compound file: {e}")))?;
    let lib = stream(&mut c, "/Library/Data").unwrap_or_default();
    let key = format!("{}/Data", fp.storage);
    let data = stream(&mut c, &key).ok_or_else(|| err(format!("{key} not in the library")))?;
    let (name, mem, _) = footprint_pcbdoc(&lib, &data, &LibModels::default())?;
    let mem = with_primitive_streams(mem)?;
    let tmp_doc = crate::temp::Temp::beside(path, "fp.PcbDoc")?;
    let mut named = edited.clone();
    if named.name() != name {
        let mut b = tr_model::BoardBuilder::from_board(named);
        b.name(&name);
        named = b.build();
    }
    let _st = crate::pcbwrite::write_pcbdoc(&named, &mem, tmp_doc.path())?;
    let written = std::fs::read(tmp_doc.path())?;
    drop(tmp_doc);
    // records the edit dropped: (kind, ordinal within the kind) of every original object missing in `named`
    let (orig, _, map) = crate::pcbdoc::read_pcbdoc_mapped(&name, &mem)?;
    let mut dropped: std::collections::BTreeSet<(u8, usize)> = Default::default();
    macro_rules! gone {
        ($store:ident, $kind:expr) => {
            for o in orig.$store().iter() {
                if named.$store().get(o.id).is_none() {
                    if let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(o.id).0) {
                        dropped.insert(($kind, ix));
                    }
                }
            }
        };
    }
    gone!(arcs, 1);
    gone!(pads, 2);
    gone!(vias, 3);
    gone!(tracks, 4);
    gone!(texts, 5);
    gone!(fills, 6);
    gone!(regions, 11);
    gone!(bodies, 12);
    let mut w = cfb::CompoundFile::open(std::io::Cursor::new(&written[..]))
        .map_err(|e| err(format!("written footprint: {e}")))?;
    let mut per: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    for t in [1u8, 2, 3, 4, 5, 6, 11, 12] {
        if let Some(d) = stream(&mut w, kind_stream(t)) {
            per.insert(t, d);
        }
    }
    let (head, spans) = record_spans(&data)?;
    let mut out = data[..head].to_vec();
    let mut ord: BTreeMap<u8, usize> = BTreeMap::new();
    let recs: BTreeMap<u8, Vec<&[u8]>> = per
        .iter()
        .map(|(k, d)| Ok((*k, kind_records(d)?)))
        .collect::<crate::Result<_>>()?;
    // surviving records keep their place (the k-th survivor of a kind is the k-th record of the written stream),
    // dropped ones are left out, added ones (the written streams' tail) follow at the end
    let mut seen: BTreeMap<u8, usize> = BTreeMap::new();
    let mut n_records = 0u32;
    for (s, e, t) in spans {
        if !matches!(t, 1 | 2 | 3 | 4 | 5 | 6 | 11 | 12) {
            out.extend_from_slice(&data[s..e]);
            n_records += 1;
            continue;
        }
        let o = seen.entry(t).or_insert(0);
        let this = *o;
        *o += 1;
        if dropped.contains(&(t, this)) {
            continue;
        }
        let k = ord.entry(t).or_insert(0);
        let v = recs.get(&t).ok_or_else(|| err("record kind vanished"))?;
        out.extend_from_slice(v.get(*k).ok_or_else(|| err("record count changed"))?);
        *k += 1;
        n_records += 1;
    }
    for (t, v) in &recs {
        let used = ord.get(t).copied().unwrap_or(0);
        for r in v.iter().skip(used) {
            out.extend_from_slice(r);
            n_records += 1;
        }
    }
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let header_key = format!("{}/Header", fp.storage);
    let mut streams = Vec::new();
    for n in names {
        let d = if n == key {
            out.clone()
        } else if n == header_key {
            // the footprint Header = its record count (corpus: every footprint)
            let mut h = listed_stream(&mut c, &n)?;
            if h.len() >= 4 {
                h[0..4].copy_from_slice(&n_records.to_le_bytes());
            }
            h
        } else {
            listed_stream(&mut c, &n)?
        };
        streams.push((n, d));
    }
    let tmp = crate::temp::Temp::beside(path, "PcbLib")?;
    crate::records::write_compound_like(tmp.path(), Some(template), &streams)?;
    let back = read_pcblib_bytes(&std::fs::read(tmp.path())?)?;
    let ok = back
        .iter()
        .find(|f| f.storage == fp.storage)
        .is_some_and(|f| crate::pcbwrite::board_difference_by_value(&f.board, &named).is_none());
    if !ok {
        return Err(err(
            "PcbLib writer self-check failed – library not replaced",
        ));
    }
    tmp.replace(path)?;
    Ok(())
}

/// The end of a note about sound records that the footprint view has no layer for.
const NOT_SHOWN: &str = "on inner copper layers not shown (kept when the library is saved)";

/// A note about a height in a unit or form the reader does not know.
const HEIGHT_UNKNOWN: &str = "its height is not read and stays as it is, only mil and mm are known";

/// `note` names a limit of the reader, not damage of the file.
pub fn is_limit(note: &str) -> bool {
    note.ends_with(NOT_SHOWN) || note.contains(HEIGHT_UNKNOWN)
}

/// Is `id` a signal layer between the outer ones, or an internal plane?
fn inner_copper(id: u8) -> bool {
    matches!(id, 2..=31 | 39..=54)
}

/// Is `note` of the board reader ("track … on layer id 5") about an object on an inner copper layer?
fn on_inner_copper(note: &str) -> bool {
    let id = note.rsplit_once(" on layer id ").map(|(_, id)| id.parse());
    matches!(id, Some(Ok(id)) if inner_copper(id))
}

/// One message for every kind of record in a footprint `Data` stream of which some gave no object of the board, and one
/// for the records on inner copper layers, which a footprint has no place for ([`is_limit`]).
fn unused_records(
    data: &[u8],
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<impl Iterator<Item = String>> {
    let mut in_file: BTreeMap<u8, usize> = BTreeMap::new();
    let mut inner = 0;
    for (start, _, kind) in record_spans(data)?.1 {
        // arcs, tracks, texts, fills and regions start with their layer, after the kind and the length
        let layer = matches!(kind, 1 | 4 | 5 | 6 | 11)
            .then(|| data.get(start + 5).copied())
            .flatten();
        if layer.is_some_and(|l| inner_copper(l) && !map.copper.contains_key(&l)) {
            inner += 1;
        } else {
            *in_file.entry(kind).or_insert(0) += 1;
        }
    }
    let mut used: BTreeMap<u8, usize> = BTreeMap::new();
    for (rec, _) in map.recs.values() {
        *used.entry(kind_of(*rec)).or_insert(0) += 1;
    }
    let lost = in_file.into_iter().filter_map(move |(kind, n)| {
        let missing = n.saturating_sub(used.get(&kind).copied().unwrap_or(0));
        (missing > 0)
            .then(|| format!("{missing} of {n} record(s) of kind {kind} could not be used"))
    });
    Ok(lost.chain((inner > 0).then(|| format!("{inner} record(s) {NOT_SHOWN}"))))
}

/// Read every footprint of a PcbLib (compound-file bytes).
pub fn read_pcblib_bytes(bytes: &[u8]) -> crate::Result<Vec<LibFootprint>> {
    read_pcblib_reported(bytes).map(|(footprints, _)| footprints)
}

/// [`read_pcblib_bytes`] with one message for everything the footprints do not hold although the file has a record of
/// it. Each message names the storage.
pub fn read_pcblib_reported(bytes: &[u8]) -> crate::Result<(Vec<LibFootprint>, Vec<String>)> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .map_err(|e| err(format!("not a compound file: {e}")))?;
    let mut notes = Vec::new();
    let lib = stream_noted(&mut c, "/Library/Data", &mut notes).unwrap_or_default();
    let models = LibModels::read(&mut c, &mut notes);
    let storages: Vec<String> = c
        .read_root_storage()
        .filter(|e| e.is_storage())
        .map(|e| e.name().to_string())
        .filter(|n| n != "Library" && n != "FileVersionInfo")
        .collect();
    let mut out = Vec::new();
    for s in storages {
        // a footprint storage has Data + Parameters (LOUT 23: FileVersionInfo and other non-footprint storages are skipped)
        if !c.exists(format!("/{s}/Parameters")) {
            continue;
        }
        let Some(data) = stream(&mut c, &format!("/{s}/Data")) else {
            notes.push(format!(
                "/{s}: left out, its data is missing or cannot be read"
            ));
            continue;
        };
        if !name_end(&data)?.1 {
            notes.push(format!(
                "/{s}: the length of the name in its data is wrong, records may be missing"
            ));
        }
        let (name, bytes, skipped) = footprint_pcbdoc(&lib, &data, &models)?;
        let params = stream_noted(&mut c, &format!("/{s}/Parameters"), &mut notes);
        let params = params.as_deref().and_then(|p| p.get(4..)).unwrap_or(&[]);
        let height = match stated_height(params) {
            StatedHeight::None => 0,
            StatedHeight::Length(c) => c,
            StatedHeight::Unknown(t) => {
                let t: String = t.chars().take(40).collect();
                notes.push(format!("/{s}: {HEIGHT_UNKNOWN} ({t})"));
                0
            }
        };
        let params = parse_props(params);
        let (board, stats, map) = crate::pcbdoc::read_pcbdoc_mapped(&name, &bytes)?;
        // limits of the model that a sound library meets too, not lost records
        let limits = [
            "through-hole pad tented on one side only",
            "through-hole pad with manual paste on one side only",
        ];
        let lost = |m: &&String| !limits.iter().any(|l| m.starts_with(l)) && !on_inner_copper(m);
        notes.extend(
            stats
                .skipped
                .iter()
                .filter(lost)
                .map(|m| format!("/{s}: {m}")),
        );
        notes.extend(unused_records(&data, &map)?.map(|m| format!("/{s}: {m}")));
        let unplaceable = unplaceable_bodies(&bytes, &board, &map)?;
        out.push(LibFootprint {
            description: params.get("DESCRIPTION").unwrap_or("").to_string(),
            height,
            name: params.get("PATTERN").map(String::from).unwrap_or(name),
            board,
            skipped,
            storage: format!("/{s}"),
            pcbdoc: std::sync::Arc::new(bytes),
            unplaceable,
            records: Default::default(),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((out, notes))
}

pub fn read_pcblib(path: &std::path::Path) -> crate::Result<Vec<LibFootprint>> {
    read_pcblib_bytes(&std::fs::read(path)?)
}

/// All libraries of one IntLib together may take this much memory once they are decompressed (deflate packs about
/// 1000 : 1, so a damaged or crafted file must not decide it).
const MAX_INTLIB_BYTES: usize = 1 << 30;

/// The zlib data `z` of stream `name`, at most `left` bytes, which are taken off `left`.
fn unpack(name: &str, z: &[u8], left: &mut usize) -> crate::Result<Vec<u8>> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(z, *left)
        .map_err(|e| err(format!("{name}: {e}")))?;
    *left -= raw.len();
    Ok(raw)
}

/// Decompressed streams of an IntLib whose path starts with `prefix` (lower case, e.g. "/pcblib/" or "/schlib/"):
/// each stream is one marker byte (2) followed by a zlib stream.
pub fn intlib_streams(path: &std::path::Path, prefix: &str) -> crate::Result<Vec<Vec<u8>>> {
    let bytes = std::fs::read(path)?;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(&bytes[..]))
        .map_err(|e| err(format!("not a compound file: {e}")))?;
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .filter(|p| p.to_ascii_lowercase().starts_with(prefix))
        .collect();
    let mut out = Vec::new();
    let mut left = MAX_INTLIB_BYTES;
    for n in names {
        let d = listed_stream(&mut c, &n)?;
        if d.is_empty() {
            continue;
        }
        out.push(unpack(&n, &d[1..], &mut left)?);
    }
    Ok(out)
}

/// Footprints of every PcbLib packed in an IntLib (`PCBLib/*` streams: marker byte 2 + zlib).
pub fn read_intlib_footprints(path: &std::path::Path) -> crate::Result<Vec<LibFootprint>> {
    read_intlib_footprints_reported(path).map(|(footprints, _)| footprints)
}

/// [`read_intlib_footprints`] with the messages of [`read_pcblib_reported`] for every library in the file.
pub fn read_intlib_footprints_reported(
    path: &std::path::Path,
) -> crate::Result<(Vec<LibFootprint>, Vec<String>)> {
    let (mut out, mut notes) = (Vec::new(), Vec::new());
    for raw in intlib_streams(path, "/pcblib/")? {
        let (footprints, more) = read_pcblib_reported(&raw)?;
        out.extend(footprints);
        notes.extend(more);
    }
    Ok((out, notes))
}

/// A footprint library without footprints (Q-300): the layout of the synthetic sample library (`sample`, confirmed
/// by the RefEDA oracle with one footprint), footprint list count 0. Only a template in memory for the first
/// footprint – a file with 0 footprints is not proven to load in the reference tool, so it is never written as is.
pub fn empty_pcblib_bytes() -> crate::Result<Vec<u8>> {
    Ok(crate::sample::lib_bytes_of(&[], b"TRNEWLIB", &[])?)
}

pub(crate) fn lib_streams(template: &[u8]) -> crate::Result<Vec<(String, Vec<u8>)>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(template))
        .map_err(|e| err(format!("not a compound file: {e}")))?;
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let d = listed_stream(&mut c, &n)?;
            Ok((n, d))
        })
        .collect()
}

/// `Library/Data` = the library record (`u32 len | props`) + the footprint list `u32 count` + per footprint
/// `u32 len | u8 len | name` (checked on the corpus library: 33 entries consume the stream exactly).
fn footprint_list(d: &[u8]) -> crate::Result<(usize, Vec<String>)> {
    let n = u32_at(d, 0).ok_or_else(|| err("Library/Data too short"))?;
    let at = 4 + n;
    let Some(cnt) = u32_at(d, at) else {
        return Ok((at, Vec::new()));
    };
    let mut i = at + 4;
    let mut v = Vec::new();
    for _ in 0..cnt {
        let l = u32_at(d, i).ok_or_else(|| err("footprint list truncated"))?;
        let s = d
            .get(i + 5..i + 4 + l)
            .ok_or_else(|| err("footprint list truncated"))?;
        v.push(s.iter().map(|&c| c as char).collect());
        i += 4 + l;
    }
    Ok((at, v))
}

fn pascal_entry(name: &str) -> Vec<u8> {
    let b: Vec<u8> = name
        .chars()
        .map(|c| {
            if (c as u32) < 256 {
                c as u32 as u8
            } else {
                b'?'
            }
        })
        .collect();
    let mut out = ((b.len() + 1) as u32).to_le_bytes().to_vec();
    out.push(b.len() as u8);
    out.extend(b);
    out
}

fn with_list(d: &[u8], names: &[String]) -> crate::Result<Vec<u8>> {
    let (at, _) = footprint_list(d)?;
    let mut out = d[..at].to_vec();
    out.extend((names.len() as u32).to_le_bytes());
    for n in names {
        out.extend(pascal_entry(n));
    }
    Ok(out)
}

fn finish_lib(
    template: &[u8],
    streams: &[(String, Vec<u8>)],
    path: &std::path::Path,
) -> crate::Result<()> {
    let tmp = crate::temp::Temp::beside(path, "PcbLib")?;
    crate::records::write_compound_like(tmp.path(), Some(template), streams)?;
    read_pcblib_bytes(&std::fs::read(tmp.path())?)?;
    tmp.replace(path)?;
    Ok(())
}

/// Tools › New Blank Footprint (R5): a new, empty footprint `name` – storage with `Data` (name header, no
/// primitives), `Header` (record count 0), `Parameters` (PATTERN / HEIGHT / DESCRIPTION / ITEMGUID / REVISIONGUID as
/// the corpus footprints have them) and an empty `WideStrings`; the `Library/Data` footprint list gets the name.
/// Written at once (temp file + rename, read back first).
pub fn add_pcblib_footprint(
    template: &[u8],
    name: &str,
    path: &std::path::Path,
) -> crate::Result<()> {
    finish_lib(template, &blank_footprint_streams(template, name)?, path)
}

/// Add New to Project › PCB Library (Q-354 D1): a new library in memory holding ONE empty footprint `name` – the
/// streams [`add_pcblib_footprint`] writes into [`empty_pcblib_bytes`] (a library is never written without a
/// footprint), read back before it is returned.
pub fn new_pcblib_bytes(name: &str) -> crate::Result<Vec<u8>> {
    let template = empty_pcblib_bytes()?;
    let out = crate::records::compound_like_bytes(
        Some(&template),
        &blank_footprint_streams(&template, name)?,
    )?;
    let back = read_pcblib_bytes(&out)?;
    if back.len() != 1 || back[0].name != name {
        return Err(err(format!(
            "new library did not read back with footprint {name}"
        )));
    }
    Ok(out)
}

/// The streams of `template` plus a new, empty footprint `name` ([`add_pcblib_footprint`]).
fn blank_footprint_streams(template: &[u8], name: &str) -> crate::Result<Vec<(String, Vec<u8>)>> {
    crate::library_name::check_footprint(name)?;
    let mut streams = lib_streams(template)?;
    if is_taken(&streams, name) {
        return Err(err(format!("the library already has {name}")));
    }
    let li = streams
        .iter()
        .position(|(n, _)| n == "/Library/Data")
        .ok_or_else(|| err("library without Library/Data"))?;
    let (_, mut list) = footprint_list(&streams[li].1)?;
    list.push(name.to_string());
    streams[li].1 = with_list(&streams[li].1, &list)?;
    streams.push((format!("/{name}/Data"), pascal_entry(name)));
    streams.push((format!("/{name}/Header"), 0u32.to_le_bytes().to_vec()));
    let params = crate::records::write_text_record(&tr_model::sch::Props(vec![
        ("PATTERN".into(), name.into()),
        ("HEIGHT".into(), "0mil".into()),
        ("DESCRIPTION".into(), String::new()),
        ("ITEMGUID".into(), String::new()),
        ("REVISIONGUID".into(), String::new()),
    ]));
    streams.push((format!("/{name}/Parameters"), params));
    streams.push((format!("/{name}/WideStrings"), vec![1, 0, 0, 0, 0]));
    Ok(streams)
}

/// Tools › Remove Footprint (R5): drop the footprint's storage (every stream under it) and its `Library/Data` list
/// entry.
pub fn remove_pcblib_footprint(
    template: &[u8],
    name: &str,
    path: &std::path::Path,
) -> crate::Result<()> {
    let fps = read_pcblib_bytes(template)?;
    let fp = fps
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| err(format!("no footprint {name}")))?;
    let prefix = format!("{}/", fp.storage);
    let storage_name = fp.storage.trim_start_matches('/').to_string();
    let mut streams: Vec<(String, Vec<u8>)> = lib_streams(template)?
        .into_iter()
        .filter(|(n, _)| !n.starts_with(&prefix))
        .collect();
    let li = streams
        .iter()
        .position(|(n, _)| n == "/Library/Data")
        .ok_or_else(|| err("library without Library/Data"))?;
    let (_, list) = footprint_list(&streams[li].1)?;
    let kept: Vec<String> = list
        .into_iter()
        .filter(|n| n != &storage_name && n != name)
        .collect();
    streams[li].1 = with_list(&streams[li].1, &kept)?;
    finish_lib(template, &streams, path)
}

/// Geometry block of a new SMD pad – the layout the reference tool's IPC footprint wizard writes (202 bytes, census of
/// its batch output R20261026T1941: 438 pads, only position / sizes / shape / rotation / pin-1 byte / unique id vary).
/// Head: top layer, flags 0x000C, no net / polygon / component.
const PAD_GEOMETRY: &str = concat!(
    "010c00ffffffffffffffffffff0000000000000000000000000000000000000000000000000000000000000000000000",
    "0001010100000000000000000100000000000000a08601000400a0860100400d0300400d030000000000000000000000",
    "00000000000101000000000000000000000001000001000000000000000000000000000000000000000000000000ec6e",
    "36dfc4b87544aaa1c419a0e393b800000000ffffff7fffffff7f00011a00000000000000000000000103000000000000",
    "00000000000000000000"
);

pub(crate) fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0))
        .collect()
}

fn put_i32(b: &mut [u8], at: usize, v: i64) {
    b[at..at + 4]
        .copy_from_slice(&(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32).to_le_bytes());
}

/// A new `Pads6`-framed record for a free SMD pad with a simple shape (round / obround, rectangle, rounded
/// rectangle). Rounded rectangles carry the 651-byte per-layer block (mid-layer sizes + shapes, alternative-shape and
/// corner-radius tables at 532 / 564 – the reader's offsets – and the top-layer entry at 640); the others none, like
/// the wizard's own round and rectangular pads.
fn new_free_smd_pad(p: &tr_model::Pad, salt: u64) -> crate::Result<Vec<u8>> {
    use tr_model::pcb::{PadShape, PadShapeKind, PadStack};
    use tr_model::units::to_refeda;
    let (layer, shape) = match &p.stack {
        PadStack::Smd { layer, shape } => (*layer, shape),
        _ => return Err(err("new library pads: SMD pads only")),
    };
    if layer != tr_model::Layer::Copper(0) {
        return Err(err("new library pads: top layer only"));
    }
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        offset,
    } = shape
    else {
        return Err(err("new library pads: simple shapes only"));
    };
    if *offset != tr_model::Point::ORIGIN {
        return Err(err("new library pads: no copper beside the hole"));
    }
    let (code, radius) = match kind {
        PadShapeKind::Round => (1u8, None),
        PadShapeKind::Rect => (2u8, None),
        PadShapeKind::RoundedRect { radius_pct } => (1u8, Some((*radius_pct).min(100))),
        other => return Err(err(format!("new library pads: shape {other:?}"))),
    };
    let (sx, sy) = (to_refeda(*size_x), to_refeda(*size_y));
    let mut g = hex(PAD_GEOMETRY);
    put_i32(&mut g, 13, to_refeda(p.position.x));
    put_i32(&mut g, 17, to_refeda(p.position.y));
    for at in [21, 29, 37] {
        put_i32(&mut g, at, sx);
        put_i32(&mut g, at + 4, sy);
    }
    g[49..52].copy_from_slice(&[code; 3]);
    g[52..60].copy_from_slice(&tr_model::units::norm_deg(p.rotation).to_le_bytes());
    // the wizard writes 0 here for pin 1 and the exposed pad, 1 for every other pad (meaning unknown)
    g[103] = u8::from(p.name != "1" && !p.name.is_empty() && code != 2);
    g[126..142].copy_from_slice(&crate::pcbwrite::fresh_guid(salt));
    // manual paste-mask expansion (the wizard's exposed pad): i32 @86 + mode byte @101 = 2, as the reader decodes it
    if let tr_model::Expansion::Manual(e) = p.paste_mask {
        put_i32(&mut g, 86, to_refeda(e));
        g[101] = 2;
    }
    let per = match radius {
        None => Vec::new(),
        Some(pct) => {
            let mut b = vec![0u8; 651];
            for k in 0..29 {
                put_i32(&mut b, 4 * k, sx);
                put_i32(&mut b, 116 + 4 * k, sy);
                b[232 + k] = code;
            }
            b[531] = 1;
            b[532..564].fill(9);
            b[564..596].fill(pct);
            b[628..640].copy_from_slice(&hex("010000000f00000004008001"));
            b[640] = 9;
            put_i32(&mut b, 641, sx);
            put_i32(&mut b, 645, sy);
            b[649] = pct;
            b
        }
    };
    let mut name = vec![0u8];
    name.extend(p.name.chars().map(|c| {
        if (c as u32) < 256 {
            c as u32 as u8
        } else {
            b'?'
        }
    }));
    if name.len() > 256 {
        return Err(err("pad designator too long"));
    }
    name[0] = (name.len() - 1) as u8;
    let mut out = vec![2u8];
    for blk in [name, vec![0], b"|&|0".to_vec(), vec![0], g, per] {
        out.extend((blk.len() as u32).to_le_bytes());
        out.extend(blk);
    }
    Ok(out)
}

/// The pads [`new_free_smd_pad`] writes in the wizard's form: top-side SMD pads of a round, rectangular or rounded
/// rectangular simple shape.
fn wizard_form_pad(p: &tr_model::Pad) -> bool {
    use tr_model::pcb::{PadShape, PadShapeKind, PadStack};
    matches!(
        &p.stack,
        PadStack::Smd {
            layer: tr_model::Layer::Copper(0),
            shape: PadShape::Simple {
                kind: PadShapeKind::Round | PadShapeKind::Rect | PadShapeKind::RoundedRect { .. },
                ..
            },
        }
    )
}

/// Q-301: a new library pad the wizard form does not cover – a through-hole pad with a round hole or a slot, a
/// bottom-side SMD pad, an octagonal SMD pad – as the PcbDoc writer's fresh `Pads6` record
/// (`pcbwrite::fresh_pad_record_on`; same record type and reader in a PcbLib footprint), no net; file copper ids
/// 1 = top, 32 = bottom of the library stack.
/// Anything that form cannot hold (square hole, hole offset, per-layer stack, rotation, paste / clearance
/// overrides, custom shapes) is [`crate::Error::NotWritable`]. RefEDA-opens UNVERIFIED (no oracle lane), as for the
/// fresh PcbDoc pad.
fn new_free_other_pad(p: &tr_model::Pad, copper_count: u8) -> crate::Result<Vec<u8>> {
    let copper: std::collections::HashMap<u8, u8> = [(1u8, 0u8), (32u8, copper_count.max(2) - 1)]
        .into_iter()
        .collect();
    let not = |e: crate::Error| {
        let why = match e {
            crate::Error::Format(m) | crate::Error::NotWritable(m) => m,
            crate::Error::Io(io) => io.to_string(),
        };
        crate::Error::NotWritable(format!("pad {}: {why}", p.name))
    };
    // the half turn of a flip leaves a simple shape as it is
    if p.rotation != 0.0 && p.rotation != 180.0 {
        return Err(not(err(
            "a turned pad needs a pad of the same kind in the library",
        )));
    }
    let tpl = crate::pcbwrite::fresh_pad_record_on(p, &copper, || Ok(0xffff)).map_err(not)?;
    let mut name = vec![0u8];
    name.extend(p.name.chars().map(|c| {
        if (c as u32) < 256 {
            c as u32 as u8
        } else {
            b'?'
        }
    }));
    if name.len() > 256 {
        return Err(err("pad designator too long"));
    }
    name[0] = (name.len() - 1) as u8;
    // the fresh record: type, then 6 × (u32 len | block); block 0 = designator, block 4 = geometry
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(6);
    let mut i = 1usize;
    for _ in 0..6 {
        let n = u32_at(&tpl, i).ok_or_else(|| err("fresh pad record truncated"))?;
        blocks.push(tpl[i + 4..i + 4 + n].to_vec());
        i += 4 + n;
    }
    blocks[0] = name;
    put_i32(&mut blocks[4], 13, tr_model::units::to_refeda(p.position.x));
    put_i32(&mut blocks[4], 17, tr_model::units::to_refeda(p.position.y));
    let mut out = vec![tpl[0]];
    for b in blocks {
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(b);
    }
    Ok(out)
}

fn close_shape(a: &tr_model::pcb::PadShape, b: &tr_model::pcb::PadShape) -> bool {
    use tr_model::pcb::PadShape;
    match (a, b) {
        (
            PadShape::Simple {
                kind: ka,
                size_x: xa,
                size_y: ya,
                ..
            },
            PadShape::Simple {
                kind: kb,
                size_x: xb,
                size_y: yb,
                ..
            },
        ) => ka == kb && (xa - xb).abs() <= 254 && (ya - yb).abs() <= 254,
        _ => false,
    }
}

/// The same kind of hole. The file rounds the length of a slot to its unit and keeps the angle as it is, so the lengths
/// are the same number of file units and the angles are equal or a half turn apart.
fn same_hole_kind(a: tr_model::HoleKind, b: tr_model::HoleKind) -> bool {
    use tr_model::units::to_refeda;
    use tr_model::HoleKind::Slot;
    match (a, b) {
        (
            Slot {
                length: la,
                rotation: ra,
            },
            Slot {
                length: lb,
                rotation: rb,
            },
        ) => {
            // the subtraction itself rounds in the last digits
            let half_turn = ((ra - rb).abs() - 180.0).abs() < 1e-9;
            to_refeda(la) == to_refeda(lb) && (ra == rb || half_turn)
        }
        _ => a == b,
    }
}

/// Read-back check of a new library pad: same side / layer, shapes (kind, sizes within one file unit) and hole.
fn same_pad_stack(a: &tr_model::Pad, b: &tr_model::Pad) -> bool {
    use tr_model::pcb::PadStack;
    match (&a.stack, &b.stack) {
        (
            PadStack::Smd {
                layer: la,
                shape: sa,
            },
            PadStack::Smd {
                layer: lb,
                shape: sb,
            },
        ) => la == lb && close_shape(sa, sb) && a.hole.is_none() && b.hole.is_none(),
        (
            PadStack::Through {
                top: ta,
                mid: ma,
                bottom: ba,
                ..
            },
            PadStack::Through {
                top: tb,
                mid: mb,
                bottom: bb,
                ..
            },
        ) => {
            close_shape(ta, tb)
                && close_shape(ma, mb)
                && close_shape(ba, bb)
                && match (&a.hole, &b.hole) {
                    (Some(h), Some(g)) => {
                        same_hole_kind(h.kind, g.kind)
                            && h.plated == g.plated
                            && (h.diameter - g.diameter).abs() <= 254
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}

/// A new free track record (49-byte body like the wizard's: head, ends, width, V7 layer code at 41).
fn new_free_track(t: &tr_model::Track) -> crate::Result<Vec<u8>> {
    use tr_model::units::to_refeda;
    let layer = crate::pcbdoc::layer_id(t.layer, &Default::default())
        .filter(|l| *l >= 33)
        .ok_or_else(|| err(format!("new library lines: layer {:?}", t.layer)))?;
    let mut b = vec![layer];
    b.extend(0x000cu16.to_le_bytes());
    b.extend([0xff; 10]);
    for v in [t.start.x, t.start.y, t.end.x, t.end.y, t.width] {
        b.extend((to_refeda(v) as i32).to_le_bytes());
    }
    b.extend([0u8; 16]);
    if let Some(c) = crate::pcbwrite::v7_code(layer) {
        b[41..45].copy_from_slice(&c.to_le_bytes());
    }
    let mut out = vec![4u8];
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b);
    Ok(out)
}

/// A new free fill record (50-byte body like the reference wizard's paste-array fills: head, corners, rotation f64,
/// V7 layer code at 42).
fn new_free_fill(f: &tr_model::pcb::Fill) -> crate::Result<Vec<u8>> {
    use tr_model::units::to_refeda;
    let layer = crate::pcbdoc::layer_id(f.layer, &Default::default())
        .filter(|l| *l >= 33)
        .ok_or_else(|| err(format!("new library fills: layer {:?}", f.layer)))?;
    let mut b = vec![layer];
    b.extend(0x000cu16.to_le_bytes());
    b.extend([0xff; 10]);
    for v in [f.corner1.x, f.corner1.y, f.corner2.x, f.corner2.y] {
        b.extend((to_refeda(v) as i32).to_le_bytes());
    }
    b.extend(f.rotation.to_le_bytes());
    b.extend([0u8; 13]);
    if let Some(c) = crate::pcbwrite::v7_code(layer) {
        b[42..46].copy_from_slice(&c.to_le_bytes());
    }
    let mut out = vec![6u8];
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b);
    Ok(out)
}

/// A new free arc record (60-byte body like the wizard's: head, centre, radius, start / end angle f64, width, V7 layer
/// code at 52).
fn new_free_arc(a: &tr_model::Arc) -> crate::Result<Vec<u8>> {
    use tr_model::units::to_refeda;
    let layer = crate::pcbdoc::layer_id(a.layer, &Default::default())
        .filter(|l| *l >= 33)
        .ok_or_else(|| err(format!("new library arcs: layer {:?}", a.layer)))?;
    let mut b = vec![layer];
    b.extend(0x000cu16.to_le_bytes());
    b.extend([0xff; 10]);
    for v in [a.center.x, a.center.y, a.radius] {
        b.extend((to_refeda(v) as i32).to_le_bytes());
    }
    b.extend(a.start_angle.to_le_bytes());
    b.extend(a.end_angle.to_le_bytes());
    b.extend((to_refeda(a.width) as i32).to_le_bytes());
    b.extend([0u8; 15]);
    if let Some(c) = crate::pcbwrite::v7_code(layer) {
        b[52..56].copy_from_slice(&c.to_le_bytes());
    }
    let mut out = vec![1u8];
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b);
    Ok(out)
}

/// A simple 3D body of a new library footprint (R5 wizard), footprint coordinates: an extruded rectangle or a
/// cylinder lying along X over the rectangle's X extent (radius = half its Y extent, axis at `standoff + radius`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LibBody {
    /// x0, y0, x1, y1 (x0 < x1, y0 < y1).
    pub rect: (Coord, Coord, Coord, Coord),
    pub standoff: Coord,
    pub overall: Coord,
    /// 0xBBGGRR (`BODYCOLOR3D`).
    pub colour: u32,
    pub cylinder: bool,
}

/// 64-bit FNV-1a – stable model ids / checksums for generated bodies (identical shapes share one id, as the reference
/// wizard's output does).
pub(crate) fn fnv64(data: &[u8], seed: u64) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// `MODELID` (a GUID) and `MODEL.CHECKSUM` of a body without a model file, derived from `shape` (identical shapes
/// share one id, as in the reference files; what the reference tool writes for such a body is not known).
pub(crate) fn shape_id(shape: &[u8]) -> (String, u32) {
    let (h1, h2) = (fnv64(shape, 1), fnv64(shape, 2));
    let guid = format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        h1 >> 32,
        (h1 >> 16) & 0xffff,
        h1 & 0xffff,
        h2 >> 48,
        h2 & 0xffff_ffff_ffff
    );
    (guid, (fnv64(shape, 3) & 0x7fff_ffff) as u32)
}

/// A new component-body record (type 12) as the reference wizard writes it: 18-byte head (layer Mechanical 13, flags,
/// no component), u32 length + |K=V| text (NUL-terminated), u32 vertex count + (f64 x, f64 y) vertices in RefEDA
/// units. Extruded box: MODELTYPE 0 with EXTRUDED.MINZ / MAXZ, model origin = rectangle centre; cylinder: MODELTYPE 2,
/// rotated 90° about Y, origin at the cylinder's start X, DZ = axis height. MODELID / CHECKSUM are derived from the
/// shape (the reference tool's own checksum algorithm is not known – UNPROVEN whether it re-computes it).
fn new_body(b: &LibBody) -> Vec<u8> {
    use crate::pcbwrite::mil_text;
    use tr_model::units::to_refeda;
    let (x0, y0, x1, y1) = b.rect;
    let r = (y1 - y0) / 2;
    let shape: Vec<u8> = [
        x1 - x0,
        y1 - y0,
        b.standoff,
        b.overall,
        b.colour as i64,
        b.cylinder as i64,
    ]
    .iter()
    .flat_map(|v| v.to_le_bytes())
    .collect();
    let (guid, checksum) = shape_id(&shape);
    let mut kv: Vec<(String, String)> = vec![
        ("V7_LAYER", "MECHANICAL13".to_string()),
        ("NAME", " ".into()),
        ("KIND", "0".into()),
        ("SUBPOLYINDEX", "-1".into()),
        ("UNIONINDEX", "0".into()),
        ("ARCRESOLUTION", "0.5mil".into()),
        ("ISSHAPEBASED", "FALSE".into()),
        ("CAVITYHEIGHT", "0mil".into()),
        ("STANDOFFHEIGHT", mil_text(b.standoff)),
        ("OVERALLHEIGHT", mil_text(b.overall)),
        ("BODYPROJECTION", "0".into()),
        ("ARCRESOLUTION", "0.5mil".into()),
        ("BODYCOLOR3D", b.colour.to_string()),
        ("BODYOPACITY3D", "1.000".into()),
        ("IDENTIFIER", String::new()),
        ("TEXTURE", String::new()),
        ("TEXTURECENTERX", "0mil".into()),
        ("TEXTURECENTERY", "0mil".into()),
        ("TEXTURESIZEX", "0mil".into()),
        ("TEXTURESIZEY", "0mil".into()),
        ("TEXTUREROTATION", " 0.00000000000000E+0000".into()),
        ("MODELID", guid),
        ("MODEL.CHECKSUM", checksum.to_string()),
        ("MODEL.EMBED", "FALSE".into()),
        ("MODEL.NAME", String::new()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let mut more = |k: &str, v: String| kv.push((k.to_string(), v));
    if b.cylinder {
        more("MODEL.2D.X", mil_text(x0));
        more("MODEL.2D.Y", mil_text((y0 + y1) / 2));
        more("MODEL.2D.ROTATION", "0.000".into());
        more("MODEL.3D.ROTX", "0.000".into());
        more("MODEL.3D.ROTY", "90.000".into());
        more("MODEL.3D.ROTZ", "0.000".into());
        more("MODEL.3D.DZ", mil_text(b.standoff + r));
        more("MODEL.MODELTYPE", "2".into());
        more("MODEL.CYLINDER.RADIUS", mil_text(r));
        more("MODEL.CYLINDER.HEIGHT", mil_text(x1 - x0));
    } else {
        more("MODEL.2D.X", mil_text((x0 + x1) / 2));
        more("MODEL.2D.Y", mil_text((y0 + y1) / 2));
        more("MODEL.2D.ROTATION", "0.000".into());
        more("MODEL.3D.ROTX", "0.000".into());
        more("MODEL.3D.ROTY", "0.000".into());
        more("MODEL.3D.ROTZ", "0.000".into());
        more("MODEL.3D.DZ", "0mil".into());
        more("MODEL.MODELTYPE", "0".into());
        more("MODEL.EXTRUDED.MINZ", mil_text(b.standoff));
        more("MODEL.EXTRUDED.MAXZ", mil_text(b.overall));
    }
    let verts: [(Coord, Coord); 4] = if b.cylinder {
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    } else {
        [(x0, y1), (x0, y0), (x1, y0), (x1, y1)]
    };
    let mut body = vec![69u8, 0x0c, 0x00];
    body.extend([0xff; 10]);
    body.extend([0u8; 5]);
    // the reference's body text has no leading '|' (unlike its other text records)
    let mut text = crate::records::write_text_record(&tr_model::sch::Props(kv));
    if text.get(4) == Some(&b'|') {
        text.remove(4);
        let n = (text.len() - 4) as u32;
        text[..4].copy_from_slice(&n.to_le_bytes());
    }
    body.extend(text);
    body.extend((verts.len() as u32).to_le_bytes());
    for (x, y) in verts {
        body.extend((to_refeda(x) as f64).to_le_bytes());
        body.extend((to_refeda(y) as f64).to_le_bytes());
    }
    let mut out = vec![12u8];
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// A component-body record that names an embedded STEP model (the synthetic sample library, QUEUE Q-096 phase 5):
/// the keys of the corpus form – [`new_body`]'s record with `MODELID` / `MODEL.CHECKSUM` / `MODEL.NAME` of the
/// model, `MODEL.EMBED=TRUE`, `MODEL.MODELTYPE=1` and `MODEL.MODELSOURCE` in the place of the extrusion keys;
/// `rect` is the stored outline and `place` the model origin (X, Y, Z) with its turns about X, Y and Z in degrees
/// (`None`: unturned at the centre of `rect`).
pub(crate) fn new_step_body(
    rect: (Coord, Coord, Coord, Coord),
    place: Option<([Coord; 3], [f64; 3])>,
    overall: Coord,
    model_id: &str,
    checksum: i32,
    name: &str,
) -> Vec<u8> {
    let r = new_body(&LibBody {
        rect,
        standoff: 0,
        overall,
        colour: 0x808080,
        cylinder: false,
    });
    let pl = u32_at(&r, 5 + 18).unwrap_or(0);
    let text = String::from_utf8_lossy(&r[5 + 22..5 + 22 + pl]).to_string();
    let mut out: Vec<String> = Vec::new();
    for kv in text.trim_end_matches('\0').split('|') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let coord = |i: usize| place.map(|(at, _)| crate::pcbwrite::mil_text(at[i]));
        let turn = |i: usize| place.map(|(_, r)| format!("{:.3}", r[i]));
        let v = match k {
            "MODELID" => model_id.to_string(),
            "MODEL.CHECKSUM" => checksum.to_string(),
            "MODEL.EMBED" => "TRUE".to_string(),
            "MODEL.NAME" => name.to_string(),
            "MODEL.MODELTYPE" => "1".to_string(),
            "MODEL.EXTRUDED.MINZ" => continue,
            "MODEL.EXTRUDED.MAXZ" => {
                out.push("MODEL.MODELSOURCE=Undefined".into());
                continue;
            }
            "MODEL.2D.X" => coord(0).unwrap_or_else(|| v.to_string()),
            "MODEL.2D.Y" => coord(1).unwrap_or_else(|| v.to_string()),
            "MODEL.3D.DZ" => coord(2).unwrap_or_else(|| v.to_string()),
            "MODEL.3D.ROTX" => turn(0).unwrap_or_else(|| v.to_string()),
            "MODEL.3D.ROTY" => turn(1).unwrap_or_else(|| v.to_string()),
            "MODEL.3D.ROTZ" => turn(2).unwrap_or_else(|| v.to_string()),
            _ => v.to_string(),
        };
        out.push(format!("{k}={v}"));
    }
    let mut t = out.join("|").into_bytes();
    t.push(0);
    let mut body = r[5..5 + 18].to_vec();
    body.extend((t.len() as u32).to_le_bytes());
    body.extend(t);
    body.extend_from_slice(&r[5 + 22 + pl..]);
    let mut rec = vec![12u8];
    rec.extend((body.len() as u32).to_le_bytes());
    rec.extend(body);
    rec
}

/// A component-body record in the OLDER form of the corpus libraries (349 of 1369 records; the synthetic sample
/// library): no `MODEL.*` keys – the outline is told by `MAINCONTOURVERTEXCOUNT` and `KIND<n>` / `VX<n>` / `VY<n>` /
/// `CX<n>` / `CY<n>` / `SA<n>` / `EA<n>` / `R<n>` keys (and by the vertex ring every body record ends with). A board
/// takes such a straight-edged body over in the board form ([`old_form_body`], QUEUE Q-154 part 1).
pub(crate) fn new_outline_body(
    rect: (Coord, Coord, Coord, Coord),
    standoff: Coord,
    overall: Coord,
) -> Vec<u8> {
    use crate::pcbwrite::mil_text;
    use tr_model::units::to_refeda;
    let (x0, y0, x1, y1) = rect;
    let verts = [(x0, y1), (x0, y0), (x1, y0), (x1, y1)];
    let mut kv: Vec<String> = vec![
        "V7_LAYER=MECHANICAL13".into(),
        "KIND=0".into(),
        "SUBPOLYINDEX=-1".into(),
        "UNIONINDEX=0".into(),
        "ARCRESOLUTION=0.5mil".into(),
        "ISSHAPEBASED=FALSE".into(),
        format!("STANDOFFHEIGHT={}", mil_text(standoff)),
        format!("OVERALLHEIGHT={}", mil_text(overall)),
        "BODYPROJECTION=0".into(),
        "ARCRESOLUTION=0.5mil".into(),
        "BODYCOLOR3D=8421504".into(),
        "BODYOPACITY3D=1.000".into(),
        format!("MAINCONTOURVERTEXCOUNT={}", verts.len()),
    ];
    for (k, (x, y)) in verts.iter().enumerate() {
        kv.push(format!("KIND{k}=0"));
        kv.push(format!("VX{k}={}", mil_text(*x)));
        kv.push(format!("VY{k}={}", mil_text(*y)));
        kv.push(format!("CX{k}=0mil"));
        kv.push(format!("CY{k}=0mil"));
        kv.push(format!("SA{k}= 0.00000000000000E+0000"));
        kv.push(format!("EA{k}= 0.00000000000000E+0000"));
        kv.push(format!("R{k}=0mil"));
    }
    let mut t = kv.join("|").into_bytes();
    t.push(0);
    let mut body = vec![69u8, 0x0c, 0x00];
    body.extend([0xff; 10]);
    body.extend([0u8; 5]);
    body.extend((t.len() as u32).to_le_bytes());
    body.extend(t);
    body.extend((verts.len() as u32).to_le_bytes());
    for (x, y) in verts {
        body.extend((to_refeda(x) as f64).to_le_bytes());
        body.extend((to_refeda(y) as f64).to_le_bytes());
    }
    let mut rec = vec![12u8];
    rec.extend((body.len() as u32).to_le_bytes());
    rec.extend(body);
    rec
}

/// [`arc_ring_points`] for the tests of this crate.
#[doc(hidden)]
pub fn arc_ring_points_for_test(
    c: (f64, f64),
    r: f64,
    sa: f64,
    ea: f64,
    res: f64,
) -> Vec<(f64, f64)> {
    arc_ring_points(c, r, sa, ea, res)
}

/// An older-form body ([`new_outline_body`]) whose four corners are arcs of radius `r` (QUEUE Q-321): the vertex order
/// of RefEDA's example library body (Item 6i) – an arc vertex at the start of each corner, a straight vertex where
/// it ends, counter-clockwise from the lower left corner; the ring holds the arcs polygonized ([`arc_ring_points`]).
pub(crate) fn new_rounded_outline_body(
    rect: (Coord, Coord, Coord, Coord),
    r: Coord,
    standoff: Coord,
    overall: Coord,
) -> Vec<u8> {
    use crate::pcbwrite::mil_text;
    use tr_model::units::to_refeda;
    let (x0, y0, x1, y1) = rect;
    // (kind, vertex, centre, start angle, end angle)
    type Vertex = (u8, (Coord, Coord), (Coord, Coord), f64, f64);
    let v: [Vertex; 8] = [
        (1, (x0, y0 + r), (x0 + r, y0 + r), 180.0, 270.0),
        (0, (x0 + r, y0), (0, 0), 0.0, 0.0),
        (1, (x1 - r, y0), (x1 - r, y0 + r), 270.0, 360.0),
        (0, (x1, y0 + r), (0, 0), 0.0, 0.0),
        (1, (x1, y1 - r), (x1 - r, y1 - r), 0.0, 90.0),
        (0, (x1 - r, y1), (0, 0), 0.0, 0.0),
        (1, (x0 + r, y1), (x0 + r, y1 - r), 90.0, 180.0),
        (0, (x0, y1 - r), (0, 0), 0.0, 0.0),
    ];
    let e = |a: f64| format!("{a:.14E}").replace('E', "E+000");
    let mut kv: Vec<String> = vec![
        "V7_LAYER=MECHANICAL13".into(),
        "KIND=0".into(),
        "SUBPOLYINDEX=-1".into(),
        "UNIONINDEX=0".into(),
        "ARCRESOLUTION=0.5mil".into(),
        "ISSHAPEBASED=TRUE".into(),
        format!("STANDOFFHEIGHT={}", mil_text(standoff)),
        format!("OVERALLHEIGHT={}", mil_text(overall)),
        "BODYPROJECTION=0".into(),
        "ARCRESOLUTION=0.5mil".into(),
        "BODYCOLOR3D=8421504".into(),
        "BODYOPACITY3D=1.000".into(),
        format!("MAINCONTOURVERTEXCOUNT={}", v.len()),
    ];
    let mut ring: Vec<(f64, f64)> = Vec::new();
    for (k, (kind, p, c, sa, ea)) in v.iter().enumerate() {
        let rk = if *kind == 1 { r } else { 0 };
        kv.push(format!("KIND{k}={kind}"));
        kv.push(format!("VX{k}={}", mil_text(p.0)));
        kv.push(format!("VY{k}={}", mil_text(p.1)));
        kv.push(format!("CX{k}={}", mil_text(c.0)));
        kv.push(format!("CY{k}={}", mil_text(c.1)));
        kv.push(format!("SA{k}= {}", e(*sa)));
        kv.push(format!("EA{k}= {}", e(*ea)));
        kv.push(format!("R{k}={}", mil_text(rk)));
        let f = |q: Coord| to_refeda(q) as f64;
        ring.push((f(p.0), f(p.1)));
        if *kind == 1 {
            let (cx, cy, rr) = (f(c.0), f(c.1), f(r));
            ring.extend(arc_ring_points((cx, cy), rr, *sa, *ea, 5_000.0));
            let a = ea.to_radians();
            ring.push(((cx + rr * a.cos()).round(), (cy + rr * a.sin()).round()));
        }
    }
    let mut t = kv.join("|").into_bytes();
    t.push(0);
    let mut body = vec![69u8, 0x0c, 0x00];
    body.extend([0xff; 10]);
    body.extend([0u8; 5]);
    body.extend((t.len() as u32).to_le_bytes());
    body.extend(t);
    body.extend((ring.len() as u32).to_le_bytes());
    for (x, y) in ring {
        body.extend(x.round().to_le_bytes());
        body.extend(y.round().to_le_bytes());
    }
    let mut rec = vec![12u8];
    rec.extend((body.len() as u32).to_le_bytes());
    rec.extend(body);
    rec
}

/// [`new_body`] for the synthetic sample library.
pub(crate) fn new_simple_body(b: &LibBody) -> Vec<u8> {
    new_body(b)
}

/// Tools › IPC Compliant Footprint Wizard… › Finish (R5): a new footprint `name` with the free SMD pads and the
/// non-copper tracks / arcs of `fp` (silkscreen, mechanical layers), its `Parameters` (PATTERN, HEIGHT, DESCRIPTION) and
/// `Header` (record count); the `Library/Data` footprint list gets the name. Written at once (temp file + rename) after
/// a read-back check: the new footprint reads back with the same pads and tracks.
pub fn add_pcblib_footprint_from(
    template: &[u8],
    name: &str,
    description: &str,
    height: Coord,
    fp: &Board,
    path: &std::path::Path,
) -> crate::Result<()> {
    add_pcblib_footprint_with_bodies(template, name, description, height, fp, &[], path)
}

/// [`add_pcblib_footprint_from`] plus simple 3D bodies ([`LibBody`]) – the wizard's extruded boxes / MELF cylinders
/// (`fp`'s own bodies are not written; the read-back check counts the new ones).
pub fn add_pcblib_footprint_with_bodies(
    template: &[u8],
    name: &str,
    description: &str,
    height: Coord,
    fp: &Board,
    bodies: &[LibBody],
    path: &std::path::Path,
) -> crate::Result<()> {
    crate::library_name::check_footprint(name)?;
    let mut streams = lib_streams(template)?;
    if is_taken(&streams, name) {
        return Err(err(format!("the library already has {name}")));
    }
    let li = streams
        .iter()
        .position(|(n, _)| n == "/Library/Data")
        .ok_or_else(|| err("library without Library/Data"))?;
    let mut data = pascal_entry(name);
    let mut n_records = 0u32;
    // Q-301: regions of a library footprint – record form in a PcbLib not measured (D-106)
    if let Some(r) = fp.regions().iter().next() {
        return Err(crate::Error::NotWritable(format!(
            "region on {:?}: the record form of a library region is not measured (D-106)",
            r.layer
        )));
    }
    for (k, p) in fp.pads().iter().enumerate() {
        if wizard_form_pad(p) {
            data.extend(new_free_smd_pad(p, k as u64)?);
        } else {
            data.extend(new_free_other_pad(p, fp.copper_count())?);
        }
        n_records += 1;
    }
    for t in fp.tracks().iter() {
        data.extend(new_free_track(t)?);
        n_records += 1;
    }
    for a in fp.arcs().iter() {
        data.extend(new_free_arc(a)?);
        n_records += 1;
    }
    for f in fp.fills().iter() {
        data.extend(new_free_fill(f)?);
        n_records += 1;
    }
    for b in bodies {
        data.extend(new_body(b));
        n_records += 1;
    }
    let (_, mut list) = footprint_list(&streams[li].1)?;
    list.push(name.to_string());
    streams[li].1 = with_list(&streams[li].1, &list)?;
    streams.push((format!("/{name}/Data"), data));
    streams.push((format!("/{name}/Header"), n_records.to_le_bytes().to_vec()));
    let params = crate::records::write_text_record(&tr_model::sch::Props(vec![
        ("PATTERN".into(), name.into()),
        ("HEIGHT".into(), crate::pcbwrite::mil_text(height)),
        ("DESCRIPTION".into(), description.into()),
        ("ITEMGUID".into(), String::new()),
        ("REVISIONGUID".into(), String::new()),
    ]));
    streams.push((format!("/{name}/Parameters"), params));
    streams.push((format!("/{name}/WideStrings"), vec![1, 0, 0, 0, 0]));
    let tmp = crate::temp::Temp::beside(path, "PcbLib.new")?;
    crate::records::write_compound_like(tmp.path(), Some(template), &streams)?;
    let back = read_pcblib_bytes(&std::fs::read(tmp.path())?);
    let ok = back.as_ref().is_ok_and(|fps| {
        fps.iter().any(|f| {
            f.name == name
                && f.board.pads().iter().count() == fp.pads().iter().count()
                && f.board.tracks().iter().count() == fp.tracks().iter().count()
                && f.board.arcs().iter().count() == fp.arcs().iter().count()
                && f.board.fills().iter().count() == fp.fills().iter().count()
                && f.board.bodies().iter().count() == bodies.len()
                && fp.pads().iter().all(|p| {
                    f.board.pads().iter().any(|q| {
                        q.name == p.name
                            && (q.position.x - p.position.x).abs() <= 254
                            && (q.position.y - p.position.y).abs() <= 254
                            && same_pad_stack(q, p)
                    })
                })
        })
    });
    if !ok {
        return Err(err(format!(
            "new footprint did not read back equal – library not changed ({})",
            back.err().map(|e| e.to_string()).unwrap_or_default()
        )));
    }
    tmp.replace(path)?;
    Ok(())
}

#[cfg(test)]
mod unpack_tests {
    #[test]
    fn libraries_above_the_memory_limit_are_an_error() {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&[7; 600], 6);
        let mut left = 1000;
        assert_eq!(super::unpack("a", &z, &mut left).unwrap(), [7; 600]);
        assert_eq!(left, 400);
        let e = super::unpack("/PCBLib/1.pcblib", &z, &mut left).unwrap_err();
        assert!(e.to_string().contains("/PCBLib/1.pcblib: "), "{e}");
    }
}

#[cfg(test)]
mod slot_read_back_tests {
    use tr_model::pcb::{Hole, HoleKind, PadShape, PadShapeKind};
    use tr_model::{mm, Coord, Pad, Point};

    fn pad(length: Coord, rotation: f64) -> Pad {
        let mut hole = Hole::round(mm(0.635), true);
        hole.kind = HoleKind::Slot { length, rotation };
        let shape = PadShape::Simple {
            kind: PadShapeKind::Round,
            size_x: mm(2.54),
            size_y: mm(2.54),
            offset: Point::ORIGIN,
        };
        let mut b = tr_model::BoardBuilder::new(2, 0);
        b.add_th_pad(None, "1", Point::ORIGIN, shape, hole, None);
        let pad = b.build().pads().iter().next().unwrap().clone();
        pad
    }

    /// One file unit is 254 of ours: 600000 of them are a slot of 1.524 mm.
    #[test]
    fn a_slot_of_another_length_or_angle_is_not_the_pad_asked_for() {
        let same = |read: Pad, asked: &Pad| super::same_pad_stack(&read, asked);
        let asked = pad(600_000 * 254, 33.3);
        assert!(same(pad(600_000 * 254, 33.3), &asked));
        for units in [599_998, 599_999, 600_001, 600_002] {
            assert!(!same(pad(units * 254, 33.3), &asked), "{units}");
        }
        for angle in [33.3005, 33.2995, 34.3, 123.3, -33.3] {
            assert!(!same(pad(600_000 * 254, angle), &asked), "{angle}");
        }
        // a half turn is the same slot
        for angle in [33.3 + 180.0, 33.3 - 180.0] {
            assert!(same(pad(600_000 * 254, angle), &asked), "{angle}");
        }
        // 1.6 mm = 629921.26 file units: only the nearest one is right
        let metric = pad(160_000_000, 90.0);
        assert!(same(pad(629_921 * 254, 90.0), &metric));
        for units in [629_920, 629_922] {
            assert!(!same(pad(units * 254, 90.0), &metric), "{units}");
        }
    }
}
