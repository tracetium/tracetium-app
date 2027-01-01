//! PcbDoc writer v9 (QUEUE Q-096): components and nets REMOVED from a board file (Engineering Change Order rows
//! Remove Component, Remove Net and the old half of Change Component Footprint).
//!
//! Pads deleted one by one, and parts deleted from a component that stays, go the same way (Q-518).
//!
//! ONE pass over the raw streams, run before every other part of the writer: the records of the removed components
//! (the `Components6` record and every primitive that names it) and the removed `Nets6` records are dropped, and
//! every place of the file that names a record by its INDEX is shifted. The rest of the writer then works on a
//! file that never held those records (see [`Removal::reduce`] for the board and the source map that go with it).
//!
//! Places that carry an index (5 corpus boards, counts and key names only – spec Q-096 §8):
//! * binary primitive heads (`Tracks6`, `Arcs6`, `Vias6`, `Fills6`, `Regions6` + `ShapeBasedRegions6`, `Texts6`,
//!   `ComponentBodies6` + `ShapeBasedComponentBodies6`; `Pads6` in its geometry block): net u16 at 3, component u16
//!   at 7. A removed net on a record that stays becomes "no net" (0xffff); a via of a removed component goes with
//!   it like every other primitive (since Q-096 phase 5 – the model knows the owner of a via).
//! * region properties `PADINDEX=<pad index + 1>` (custom pad shape): the region goes with its pad.
//! * `Connections6`: net u16 at 3 of a record; see `pcbwrite_connections`.
//! * `Polygons6` `NET=<net index>` (a pour of a removed net loses the key).
//! * `PrimitiveGuids`: `u32 kind | u32 index | guid` – one entry per net (0x0208), component (0x0309) and primitive.
//! * text side streams: `UniqueIDPrimitiveInformation` (`PRIMITIVEOBJECTID` + `PRIMITIVEINDEX`), `CustomShapes` /
//!   `CustomMaskShapes` (`PRIMITIVEINDEX` = pad), `CustomReliefs` (`OBJECTID` = pad or via + `PRIMITIVEINDEX`),
//!   `SharedUnion` (`OBJECTID` + `PRIMITIVEINDEX`, `REF<n>OBJID` +
//!   `REF<n>INDEX`), `T…Violation` (`PRIM<n>ID` + `PRIM<n>INDEX`) – kinds by NAME.
//! * `PrimitiveParameters`: groups `ID=Component#<index>`.
//! * `PadViaCacheLibraryLinksSection`: `u8 | u32 index | u8 kind (2 pad, 3 via) | u32 entry`.
//! * `DrillManager`: `i32 | u32 tools | tools × (u32 len | text | u32 n | n × pad index | u32 m | m × via index) | rest`.
//! * `Dimensions6` `REFERENCE<n>PRIM` (+ `REFERENCE<n>OBJECTID` 1 = arc, 2 = pad, 3 = via, 4 = track).
//! * `LettersGeometry/PrimIndexes`: `u32 n | n × (u32 kind, u32 index) | u32 0` – kind 13 (dimension) only.
//!
//! A file with a stream this pass does not know, or with a non-empty stream whose layout is unknown, loses nothing:
//! the save is refused by the NAME of that stream ([`refusal`]). What the reference tool makes of a file after
//! the pass is UNVERIFIED (no oracle lane).
//!
//! Licence: MIT OR Apache-2.0.

use crate::pcbdoc::{Rec, SourceMap};
use crate::pcbwrite_connections as connections;
use std::collections::BTreeSet;
use tr_model::{Board, BoardBuilder};

fn err(m: impl Into<String>) -> crate::Error {
    crate::Error::Format(m.into())
}

/// Streams (first path part) that hold no record index of a removable kind: copied as they are.
const PLAIN: &[&str] = &[
    "Advanced Placer Options6",
    "Board6",
    "BoardRegions",
    "Classes6",
    "ConstraintManager",
    "Design Rule Checker Options6",
    "DifferentialPairs6",
    "EmbeddedFonts6",
    "FileHeader",
    "FileHeaderSix",
    "FileVersionInfo",
    "LayerKindMapping",
    "Models",
    "PadViaLibrary",
    "PadViaLibraryCache",
    "Pin Swap Options6",
    "Rules6",
    "SignalClasses",
    "SmartUnions",
    "Texts",
    "UnionNames",
    "WideStrings6",
];

/// Thermal relief conductors moved by hand (Q-438), one text record per pad or via.
const CUSTOM_RELIEFS: &str = "CustomReliefs";

/// Streams the pass rewrites.
const HANDLED: &[&str] = &[
    "Nets6",
    "Components6",
    "Pads6",
    "Tracks6",
    "Arcs6",
    "Vias6",
    "Fills6",
    "Regions6",
    "ShapeBasedRegions6",
    "ComponentBodies6",
    "ShapeBasedComponentBodies6",
    "Texts6",
    "Polygons6",
    "PrimitiveGuids",
    "UniqueIDPrimitiveInformation",
    "PrimitiveParameters",
    "PadViaCacheLibraryLinksSection",
    "DrillManager",
    "Dimensions6",
    "CustomShapes",
    "CustomMaskShapes",
    CUSTOM_RELIEFS,
    connections::STREAM,
    "SharedUnion",
    "LettersGeometry",
];

/// Streams whose layout is unknown: fine while they are empty (they are on every corpus board but one).
const MUST_BE_EMPTY: &[&str] = &[
    "FromTos6",
    "PinPairsSection",
    "ExtendedPrimitiveInformation",
    "Coordinates6",
    "EmbeddedBoards6",
    "Embeddeds6",
    "ModelsNoEmbed",
    "PadViaLibraryLinks",
    "Textures",
    "WaivedViolations",
    "ViaInstancing",
    "SimbeorCacheSection",
];

fn stem(name: &str) -> &str {
    let n = name.trim_start_matches('/');
    n.split('/').next().unwrap_or(n)
}

fn is_violation(stem: &str) -> bool {
    stem.len() > 10 && stem.starts_with('T') && stem.ends_with("Violation")
}

pub(crate) fn find<'a>(streams: &'a [(String, Vec<u8>)], key: &str) -> Option<&'a Vec<u8>> {
    streams
        .iter()
        .find(|(n, _)| n.trim_start_matches('/') == key)
        .map(|(_, d)| d)
}

pub(crate) fn find_mut<'a>(
    streams: &'a mut [(String, Vec<u8>)],
    key: &str,
) -> Option<&'a mut Vec<u8>> {
    streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == key)
        .map(|(_, d)| d)
}

fn u32_le(d: &[u8], o: usize) -> Option<usize> {
    d.get(o..o + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
}

fn u16_le(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
}

/// Why nothing can be removed from this file – the name of the stream that stands in the way – or `None`.
/// Asked by the Engineering Change Order window at Validate and by the pass itself.
pub fn refusal(streams: &[(String, Vec<u8>)]) -> Option<String> {
    let refuse = |s: &str, why: &str| {
        Some(format!(
            "the board file's stream {s} {why} – nothing can be removed from this file yet"
        ))
    };
    let mut stems: Vec<&str> = streams.iter().map(|(n, _)| stem(n)).collect();
    stems.sort_unstable();
    stems.dedup();
    for s in stems {
        if PLAIN.contains(&s) || HANDLED.contains(&s) || is_violation(s) {
            continue;
        }
        if MUST_BE_EMPTY.contains(&s) {
            let header = find(streams, &format!("{s}/Header")).and_then(|h| u32_le(h, 0));
            let empty = match header {
                Some(n) => n == 0,
                None => streams
                    .iter()
                    .filter(|(n, _)| stem(n) == s)
                    .all(|(_, d)| d.is_empty()),
            };
            if !empty {
                return refuse(s, "is not empty and its layout is not known");
            }
            continue;
        }
        return refuse(s, "is not known");
    }
    if let Some(d) = find(streams, "LettersGeometry/PrimIndexes") {
        match letters_kinds(d) {
            Some(kinds) if kinds.iter().all(|k| *k == 13) => {}
            Some(_) => {
                return refuse(
                    "LettersGeometry/PrimIndexes",
                    "names another object kind than a dimension",
                )
            }
            None => return refuse("LettersGeometry/PrimIndexes", "cannot be read"),
        }
    }
    if let Some(d) = find(streams, &format!("{CUSTOM_RELIEFS}/Data")) {
        if !names_pads_and_vias(d) {
            return refuse(CUSTOM_RELIEFS, "cannot be read");
        }
    }
    if let Some(d) = find(streams, &format!("{}/Data", connections::STREAM)) {
        if !connections::readable(d) {
            return refuse(connections::STREAM, "cannot be read");
        }
    }
    None
}

/// Whether every record of `CustomReliefs` names its pad or via.
fn names_pads_and_vias(d: &[u8]) -> bool {
    let named = |(s, e): (usize, usize)| {
        let body = &d[s + 4..e];
        let ps = pairs(body);
        matches!(value(body, &ps, "OBJECTID"), Some(b"Pad" | b"Via"))
            && value(body, &ps, "PRIMITIVEINDEX").is_some_and(|v| index_of(v).is_some())
    };
    text_frames(d, CUSTOM_RELIEFS).is_ok_and(|f| f.into_iter().all(named))
}

/// Why nothing can be removed from a board file: [`refusal`], or what the pass finds in the lists when it reads all of
/// them and takes nothing out (Q-518).
pub fn removal_refusal(template: &[u8]) -> Option<String> {
    let mut streams = match read_streams(template) {
        Ok(s) => s,
        Err(e) => return Some(e.to_string()),
    };
    refusal(&streams).or_else(|| match pass(&mut streams, &Removal::default()) {
        Err(crate::Error::Format(why)) => Some(why),
        other => other.err().map(|e| e.to_string()),
    })
}

/// Every stream of a compound file, in walk order.
pub(crate) fn read_streams(template: &[u8]) -> crate::Result<Vec<(String, Vec<u8>)>> {
    use std::io::Read;
    let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(template))
        .map_err(|e| err(format!("template is not a compound file: {e}")))?;
    let names: Vec<String> = comp
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut streams: Vec<(String, Vec<u8>)> = Vec::new();
    for n in names {
        let mut data = Vec::new();
        comp.open_stream(&n)?.read_to_end(&mut data)?;
        streams.push((n, data));
    }
    Ok(streams)
}

/// Object kinds named in `LettersGeometry/PrimIndexes` (`u32 n | n × (u32 kind, u32 index) | u32 0` per record).
fn letters_kinds(d: &[u8]) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o < d.len() {
        let n = u32_le(d, o)?;
        o += 4;
        for _ in 0..n {
            out.push(u32_le(d, o)? as u32);
            u32_le(d, o + 4)?;
            o += 8;
        }
        if u32_le(d, o)? != 0 {
            return None;
        }
        o += 4;
    }
    Some(out)
}

/// What a save removes from the file.
#[derive(Debug, Default, Clone)]
pub(crate) struct Removal {
    /// `Components6` record indices.
    pub comps: BTreeSet<usize>,
    /// `Nets6` record indices.
    pub nets: BTreeSet<usize>,
    /// Records of single pads, and of parts of a component that stays (Q-518).
    pub parts: Dropped,
    comp_ids: Vec<tr_model::ComponentId>,
    net_ids: Vec<tr_model::NetId>,
    /// The objects that the dimensions of the file measure.
    numbers: crate::pcbwrite_dims::Numbers,
}

/// Record indices the pass dropped, per stream (the twin streams share their set).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Dropped {
    pub pads: BTreeSet<usize>,
    pub tracks: BTreeSet<usize>,
    pub arcs: BTreeSet<usize>,
    pub fills: BTreeSet<usize>,
    pub regions: BTreeSet<usize>,
    pub texts: BTreeSet<usize>,
    pub bodies: BTreeSet<usize>,
    pub vias: BTreeSet<usize>,
}

impl Dropped {
    pub fn count(&self) -> usize {
        self.pads.len()
            + self.tracks.len()
            + self.arcs.len()
            + self.fills.len()
            + self.regions.len()
            + self.texts.len()
            + self.bodies.len()
            + self.vias.len()
    }
    fn of_mut(&mut self, r: Rec) -> Option<&mut BTreeSet<usize>> {
        Some(match r {
            Rec::Pads => &mut self.pads,
            Rec::Tracks => &mut self.tracks,
            Rec::Arcs => &mut self.arcs,
            Rec::Fills => &mut self.fills,
            Rec::Regions => &mut self.regions,
            Rec::Texts => &mut self.texts,
            Rec::Bodies => &mut self.bodies,
            Rec::Vias => &mut self.vias,
            Rec::Components => return None,
        })
    }
    fn of(&self, r: Rec) -> Option<&BTreeSet<usize>> {
        Some(match r {
            Rec::Pads => &self.pads,
            Rec::Tracks => &self.tracks,
            Rec::Arcs => &self.arcs,
            Rec::Fills => &self.fills,
            Rec::Regions => &self.regions,
            Rec::Texts => &self.texts,
            Rec::Bodies => &self.bodies,
            Rec::Vias => &self.vias,
            Rec::Components => return None,
        })
    }
}

pub(crate) fn shift(set: &BTreeSet<usize>, ix: usize) -> Option<usize> {
    if set.contains(&ix) {
        None
    } else {
        Some(ix - set.range(..ix).count())
    }
}

impl Removal {
    /// The components and nets of the file (`orig`, `map`) that the edited board no longer has.
    pub fn find(orig: &Board, e: &Board, map: &SourceMap) -> crate::Result<Removal> {
        let mut r = Removal {
            numbers: crate::pcbwrite_dims::numbers(orig, &map.recs),
            ..Default::default()
        };
        for c in orig.components().iter() {
            if e.components().get(c.id).is_some() {
                continue;
            }
            match map.recs.get(&tr_model::ObjectId::from(c.id).0) {
                Some(&(Rec::Components, ix)) => {
                    r.comps.insert(ix);
                    r.comp_ids.push(c.id);
                }
                _ => {
                    return Err(err(format!(
                        "removed component {} has no source record",
                        c.designator
                    )))
                }
            }
        }
        for (ix, id) in map.nets.iter().enumerate() {
            if e.nets().get(*id).is_none() {
                r.nets.insert(ix);
                r.net_ids.push(*id);
            }
        }
        r.find_parts(orig, e, map)?;
        Ok(r)
    }

    /// Pads, free ones too, and other parts of components that are gone while their component stays. The designator
    /// and the comment are left to the writer, which refuses to lose them.
    fn find_parts(&mut self, orig: &Board, e: &Board, map: &SourceMap) -> crate::Result<()> {
        let stays = |c: Option<tr_model::ComponentId>| c.is_some_and(|c| e.component(c).is_some());
        let mut gone: Vec<tr_model::ObjectId> = Vec::new();
        let pads = orig.pads().iter().filter(|p| e.pad(p.id).is_none());
        let pads = pads.filter(|p| p.component.is_none() || stays(p.component));
        gone.extend(pads.map(|p| tr_model::ObjectId::from(p.id)));
        macro_rules! parts {
            ($($store:ident),*) => {$(
                let lost = orig.$store().iter().filter(|x| e.$store().get(x.id).is_none());
                let lost = lost.filter(|x| stays(x.component));
                gone.extend(lost.map(|x| tr_model::ObjectId::from(x.id)));
            )*};
        }
        parts!(tracks, arcs, vias, fills, regions, bodies);
        for id in gone {
            let record = map.recs.get(&id.0);
            let set = record.and_then(|(rec, ix)| Some((self.parts.of_mut(*rec)?, *ix)));
            let (set, ix) = set.ok_or_else(|| err("a deleted object has no source record"))?;
            set.insert(ix);
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.comps.is_empty() && self.nets.is_empty() && self.parts.count() == 0
    }

    /// Records of `Components6` and `Nets6` dropped.
    pub fn count(&self) -> usize {
        self.comps.len() + self.nets.len()
    }

    /// The file's board and source map as they are after the pass: the removed nets, components and every object
    /// whose record was dropped are gone (object ids of the rest stay), record indices and net indices shifted.
    pub fn reduce(&self, orig: &Board, map: &SourceMap, dropped: &Dropped) -> (Board, SourceMap) {
        let mut b = BoardBuilder::from_board(orig.clone());
        for n in &self.net_ids {
            b.remove(*n);
        }
        for c in &self.comp_ids {
            b.remove(*c);
        }
        let mut out = SourceMap {
            copper: map.copper.clone(),
            rules: map.rules.clone(),
            ..Default::default()
        };
        for (id, &(rec, ix)) in &map.recs {
            let nix = match rec {
                Rec::Components => shift(&self.comps, ix),
                _ => dropped.of(rec).and_then(|s| shift(s, ix)),
            };
            match nix {
                Some(nix) => {
                    out.recs.insert(*id, (rec, nix));
                }
                None => {
                    b.remove(tr_model::ObjectId(*id));
                }
            }
        }
        out.nets = map
            .nets
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.nets.contains(i))
            .map(|(_, n)| *n)
            .collect();
        (b.build(), out)
    }
}

/// Offset of the binary head (layer, flags, net, polygon, component) in a record of `rec`'s stream.
fn head_at(rec: &[u8], pads: bool) -> crate::Result<usize> {
    if !pads {
        return Ok(5);
    }
    let mut o = 1usize;
    for _ in 0..4 {
        o += 4 + u32_le(rec, o).ok_or_else(|| err("Pads6: a record ends early"))?;
    }
    Ok(o + 4)
}

fn bin_frames(d: &[u8], what: &str) -> crate::Result<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < d.len() {
        let n = u32_le(d, i + 1).ok_or_else(|| err(format!("{what}: a record ends early")))?;
        let e = (i + 5).checked_add(n).filter(|e| *e <= d.len());
        let Some(e) = e else {
            return Err(err(format!("{what}: a record ends early")));
        };
        out.push((i, e));
        i = e;
    }
    Ok(out)
}

fn block_frames(d: &[u8], blocks: usize, what: &str) -> crate::Result<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < d.len() {
        let s = i;
        i += 1;
        for _ in 0..blocks {
            let n = u32_le(d, i).ok_or_else(|| err(format!("{what}: a record ends early")))?;
            i = (i + 4)
                .checked_add(n)
                .filter(|e| *e <= d.len())
                .ok_or_else(|| err(format!("{what}: a record ends early")))?;
        }
        out.push((s, i));
    }
    Ok(out)
}

pub(crate) fn text_frames(d: &[u8], what: &str) -> crate::Result<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < d.len() {
        let n = u32_le(d, i).ok_or_else(|| err(format!("{what}: a record ends early")))?;
        let e = (i + 4).checked_add(n).filter(|e| *e <= d.len());
        let Some(e) = e else {
            return Err(err(format!("{what}: a record ends early")));
        };
        out.push((i, e));
        i = e;
    }
    Ok(out)
}

/// `(key, value start, value end)` of every `|KEY=value` pair of a text.
fn pairs(text: &[u8]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        if text[i] != b'|' {
            i += 1;
            continue;
        }
        let ks = i + 1;
        let mut j = ks;
        while j < text.len() && text[j] != b'=' && text[j] != b'|' && text[j] != 0 {
            j += 1;
        }
        if j < text.len() && text[j] == b'=' {
            let vs = j + 1;
            let mut ve = vs;
            while ve < text.len() && text[ve] != b'|' && text[ve] != 0 {
                ve += 1;
            }
            out.push((text[ks..j].iter().map(|&b| b as char).collect(), vs, ve));
            i = ve;
        } else {
            i = j.max(i + 1);
        }
    }
    out
}

fn value<'a>(text: &'a [u8], ps: &[(String, usize, usize)], key: &str) -> Option<&'a [u8]> {
    ps.iter()
        .find(|(k, _, _)| k == key)
        .map(|(_, s, e)| &text[*s..*e])
}

/// A value that is a record index (decimal, not negative).
fn index_of(v: &[u8]) -> Option<usize> {
    std::str::from_utf8(v).ok()?.trim().parse::<usize>().ok()
}

/// The set a kind NAME of a side stream shifts by: `Ok(None)` = a kind this pass never drops.
fn set_by_name<'a>(
    name: &[u8],
    d: &'a Dropped,
    rm: &'a Removal,
    stream: &str,
) -> crate::Result<Option<&'a BTreeSet<usize>>> {
    Ok(Some(match name {
        b"Pad" => &d.pads,
        b"Track" => &d.tracks,
        b"Arc" => &d.arcs,
        b"Fill" => &d.fills,
        b"Text" => &d.texts,
        b"Region" => &d.regions,
        b"Component" => &rm.comps,
        b"Net" => &rm.nets,
        b"Via" => &d.vias,
        b"Polygon" | b"Dimension" => return Ok(None),
        other => {
            return Err(err(format!(
                "the board file's stream {stream} names an object kind this version does not know ({}) – nothing can be removed from this file yet",
                String::from_utf8_lossy(other)
            )))
        }
    }))
}

/// Rewrite one text record body: `edits` = (value start, value end, new value).
fn apply(text: &[u8], mut edits: Vec<(usize, usize, String)>) -> Vec<u8> {
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut t = text.to_vec();
    for (s, e, v) in edits {
        t.splice(s..e, v.bytes());
    }
    t
}

fn framed_text(body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

pub(crate) fn set_header(streams: &mut [(String, Vec<u8>)], stem: &str, n: usize) {
    if let Some(h) = find_mut(streams, &format!("{stem}/Header")) {
        if h.len() >= 4 {
            h[0..4].copy_from_slice(&(n as u32).to_le_bytes());
        }
    }
}

/// A text side stream whose records name primitives by kind name + index: `keys(pairs, text)` gives, per index key,
/// the kind name. A record that names a dropped primitive is dropped; the header counts the records.
fn text_side_stream(
    streams: &mut [(String, Vec<u8>)],
    st: &str,
    d: &Dropped,
    rm: &Removal,
    kind_key: &dyn Fn(&str) -> Option<String>,
    fixed: Option<&[u8]>,
) -> crate::Result<()> {
    let key = format!("{st}/Data");
    let Some(data) = find(streams, &key).cloned() else {
        return Ok(());
    };
    let mut out = Vec::with_capacity(data.len());
    let mut n = 0usize;
    for (s, e) in text_frames(&data, st)? {
        let body = &data[s + 4..e];
        let ps = pairs(body);
        let mut edits = Vec::new();
        let mut drop = false;
        for (k, vs, ve) in &ps {
            let name: Option<Vec<u8>> = match fixed {
                Some(f) if k == "PRIMITIVEINDEX" => Some(f.to_vec()),
                Some(_) => None,
                None => kind_key(k).map(|kk| value(body, &ps, &kk).unwrap_or(b"").to_vec()),
            };
            let Some(name) = name else { continue };
            let Some(ix) = index_of(&body[*vs..*ve]) else {
                // an index of a kind the pass renumbers must be a number, or the entry would outlive its object
                if matches!(set_by_name(&name, d, rm, st), Ok(Some(_))) {
                    return Err(err(format!(
                        "the board file's stream {st} has an entry whose {k} is not a record number ({k}={}, {}) \
                         – nothing can be removed from this file yet",
                        String::from_utf8_lossy(&body[*vs..*ve]),
                        String::from_utf8_lossy(&name)
                    )));
                }
                continue;
            };
            let Some(set) = set_by_name(&name, d, rm, st)? else {
                continue;
            };
            match shift(set, ix) {
                None => drop = true,
                Some(nix) if nix != ix => edits.push((*vs, *ve, nix.to_string())),
                Some(_) => {}
            }
        }
        if drop {
            continue;
        }
        n += 1;
        if edits.is_empty() {
            out.extend_from_slice(&data[s..e]);
        } else {
            out.extend(framed_text(&apply(body, edits)));
        }
    }
    if let Some(dst) = find_mut(streams, &key) {
        *dst = out;
    }
    set_header(streams, st, n);
    Ok(())
}

/// The pass: drop the records of `rm` from `streams` and shift every index (module doc). Nothing is changed when it
/// fails. Returns the primitive records it dropped.
pub(crate) fn remove_from_streams(
    streams: &mut Vec<(String, Vec<u8>)>,
    rm: &Removal,
) -> crate::Result<Dropped> {
    if let Some(why) = refusal(streams) {
        return Err(err(why));
    }
    let mut work = streams.clone();
    let d = pass(&mut work, rm)?;
    *streams = work;
    Ok(d)
}

const PRIMS: &[(&str, Option<usize>)] = &[
    ("Pads6", Some(6)),
    ("Tracks6", None),
    ("Arcs6", None),
    ("Vias6", None),
    ("Fills6", None),
    ("Regions6", None),
    ("ShapeBasedRegions6", None),
    ("ComponentBodies6", None),
    ("ShapeBasedComponentBodies6", None),
    ("Texts6", Some(2)),
];

/// The kind of the records of a primitive stream; the twin streams share it.
fn stream_kind(st: &str) -> Rec {
    match st {
        "Pads6" => Rec::Pads,
        "Tracks6" => Rec::Tracks,
        "Arcs6" => Rec::Arcs,
        "Vias6" => Rec::Vias,
        "Fills6" => Rec::Fills,
        "Regions6" | "ShapeBasedRegions6" => Rec::Regions,
        "Texts6" => Rec::Texts,
        _ => Rec::Bodies,
    }
}

fn prim_frames(st: &str, blocks: Option<usize>, d: &[u8]) -> crate::Result<Vec<(usize, usize)>> {
    match blocks {
        Some(k) => block_frames(d, k, st),
        None => bin_frames(d, st),
    }
}

/// `PADINDEX` value range in a region record (properties text after the 18-byte head), with the pad index.
fn region_pad(rec: &[u8]) -> Option<(usize, usize, usize)> {
    let pl = u32_le(rec, 23)?;
    let text = rec.get(27..27 + pl)?;
    let ps = pairs(text);
    let (_, s, e) = ps.iter().find(|(k, _, _)| k == "PADINDEX")?;
    let v = index_of(&text[*s..*e])?;
    Some((27 + s, 27 + e, v.checked_sub(1)?))
}

fn pass(streams: &mut [(String, Vec<u8>)], rm: &Removal) -> crate::Result<Dropped> {
    let mut d = Dropped::default();
    // 1. which primitive records go: the parts deleted one by one, the ones that name a removed component, and the
    //    custom shape regions of the pads that go
    for (st, blocks) in PRIMS {
        let Some(data) = find(streams, &format!("{st}/Data")) else {
            continue;
        };
        let mut set = rm.parts.of(stream_kind(st)).cloned().unwrap_or_default();
        for (ix, (s, e)) in prim_frames(st, *blocks, data)?.into_iter().enumerate() {
            let rec = &data[s..e];
            let h = head_at(rec, *st == "Pads6")?;
            let comp = u16_le(rec, h + 7)
                .ok_or_else(|| err(format!("{st}: a record ends early")))?
                as usize;
            let by_pad = st.contains("Regions")
                && region_pad(rec).is_some_and(|(_, _, p)| d.pads.contains(&p));
            if (comp != 0xffff && rm.comps.contains(&comp)) || by_pad {
                set.insert(ix);
            }
        }
        match *st {
            "Vias6" => d.vias = set,
            "Pads6" => d.pads = set,
            "Tracks6" => d.tracks = set,
            "Arcs6" => d.arcs = set,
            "Fills6" => d.fills = set,
            "Texts6" => d.texts = set,
            "Regions6" => d.regions = set,
            "ComponentBodies6" => d.bodies = set,
            "ShapeBasedRegions6" | "ShapeBasedComponentBodies6" => {
                let (plain, twin) = if *st == "ShapeBasedRegions6" {
                    (&d.regions, "Regions6")
                } else {
                    (&d.bodies, "ComponentBodies6")
                };
                let n_twin = find(streams, &format!("{twin}/Data"))
                    .map(|x| bin_frames(x, twin).map(|f| f.len()))
                    .transpose()?
                    .unwrap_or(0);
                let n_own = bin_frames(data, st)?.len();
                if n_own != n_twin || &set != plain {
                    return Err(err(format!(
                        "the board file's streams {twin} and {st} disagree – nothing can be removed from this file yet"
                    )));
                }
            }
            _ => {}
        }
    }
    let net_of = |n: u16| -> u16 {
        if n == 0xffff {
            return n;
        }
        match shift(&rm.nets, n as usize) {
            Some(x) => x as u16,
            None => 0xffff,
        }
    };
    let comp_of = |c: u16| -> u16 {
        if c == 0xffff {
            return c;
        }
        match shift(&rm.comps, c as usize) {
            Some(x) => x as u16,
            None => 0xffff,
        }
    };
    // 2. the primitive streams
    for (st, blocks) in PRIMS {
        let key = format!("{st}/Data");
        let Some(data) = find(streams, &key).cloned() else {
            continue;
        };
        let set: &BTreeSet<usize> = match *st {
            "Pads6" => &d.pads,
            "Tracks6" => &d.tracks,
            "Arcs6" => &d.arcs,
            "Fills6" => &d.fills,
            "Texts6" => &d.texts,
            "Regions6" | "ShapeBasedRegions6" => &d.regions,
            "ComponentBodies6" | "ShapeBasedComponentBodies6" => &d.bodies,
            "Vias6" => &d.vias,
            _ => &BTreeSet::new(),
        };
        let mut out = Vec::with_capacity(data.len());
        let mut n = 0usize;
        for (ix, (s, e)) in prim_frames(st, *blocks, &data)?.into_iter().enumerate() {
            if set.contains(&ix) {
                continue;
            }
            n += 1;
            let mut rec = data[s..e].to_vec();
            let h = head_at(&rec, *st == "Pads6")?;
            let net = u16_le(&rec, h + 3).unwrap_or(0xffff);
            let comp = u16_le(&rec, h + 7).unwrap_or(0xffff);
            rec[h + 3..h + 5].copy_from_slice(&net_of(net).to_le_bytes());
            rec[h + 7..h + 9].copy_from_slice(&comp_of(comp).to_le_bytes());
            if st.contains("Regions") {
                if let Some((vs, ve, pad)) = region_pad(&rec) {
                    let np = shift(&d.pads, pad).expect("a region of a dropped pad is dropped");
                    if np != pad {
                        let new = (np + 1).to_string();
                        let delta = new.len() as i64 - (ve - vs) as i64;
                        rec.splice(vs..ve, new.bytes());
                        let pl = (u32_le(&rec, 23).unwrap_or(0) as i64 + delta) as u32;
                        rec[23..27].copy_from_slice(&pl.to_le_bytes());
                        let rl = (rec.len() - 5) as u32;
                        rec[1..5].copy_from_slice(&rl.to_le_bytes());
                    }
                }
            }
            out.extend_from_slice(&rec);
        }
        if let Some(dst) = find_mut(streams, &key) {
            *dst = out;
        }
        set_header(streams, st, n);
    }
    // 3. Nets6 / Components6
    for (st, set) in [("Nets6", &rm.nets), ("Components6", &rm.comps)] {
        let key = format!("{st}/Data");
        let Some(data) = find(streams, &key).cloned() else {
            if set.is_empty() {
                continue;
            }
            return Err(err(format!("the board file has no stream {st}")));
        };
        let fr = text_frames(&data, st)?;
        if set.iter().any(|i| *i >= fr.len()) {
            return Err(err(format!("{st}: a removed record is not in the file")));
        }
        let mut out = Vec::with_capacity(data.len());
        for (ix, (s, e)) in fr.iter().enumerate() {
            if !set.contains(&ix) {
                out.extend_from_slice(&data[*s..*e]);
            }
        }
        if let Some(dst) = find_mut(streams, &key) {
            *dst = out;
        }
        set_header(streams, st, fr.len() - set.len());
    }
    connections::remove(streams, rm)?;
    // 4. Polygons6: NET = net index
    if let Some(data) = find(streams, "Polygons6/Data").cloned() {
        let mut out = Vec::with_capacity(data.len());
        for (s, e) in text_frames(&data, "Polygons6")? {
            let body = &data[s + 4..e];
            let ps = pairs(body);
            let hit = ps
                .iter()
                .find(|(k, _, _)| k == "NET")
                .and_then(|(_, vs, ve)| index_of(&body[*vs..*ve]).map(|ix| (*vs, *ve, ix)));
            match hit {
                Some((vs, ve, ix)) => match shift(&rm.nets, ix) {
                    Some(nix) if nix == ix => out.extend_from_slice(&data[s..e]),
                    Some(nix) => {
                        out.extend(framed_text(&apply(body, vec![(vs, ve, nix.to_string())])))
                    }
                    None => {
                        // the pour of a removed net: no net (the key goes, with its leading '|')
                        let mut t = body.to_vec();
                        t.drain(vs - "|NET=".len()..ve);
                        out.extend(framed_text(&t));
                    }
                },
                None => out.extend_from_slice(&data[s..e]),
            }
        }
        if let Some(dst) = find_mut(streams, "Polygons6/Data") {
            *dst = out;
        }
    }
    // 5. PrimitiveGuids
    if let Some(data) = find(streams, "PrimitiveGuids/Data").cloned() {
        let mut out = Vec::with_capacity(data.len());
        let mut n = 0usize;
        for c in data.chunks(24) {
            if c.len() < 24 {
                return Err(err("PrimitiveGuids: an entry ends early"));
            }
            let kind = u32_le(c, 0).unwrap_or(0);
            let ix = u32_le(c, 4).unwrap_or(0);
            let set: Option<&BTreeSet<usize>> = match kind {
                0x0208 => Some(&rm.nets),
                0x0309 => Some(&rm.comps),
                0x0E02 => Some(&d.pads),
                0x0F03 => Some(&d.vias),
                0x1004 => Some(&d.tracks),
                0x0D01 => Some(&d.arcs),
                0x1206 => Some(&d.fills),
                0x1105 => Some(&d.texts),
                0x1359 | 0x1459 => Some(&d.regions),
                0x155A | 0x165A => Some(&d.bodies),
                _ => None,
            };
            let nix = match set {
                Some(set) => match shift(set, ix) {
                    Some(x) => x,
                    None => continue,
                },
                None => ix,
            };
            out.extend_from_slice(&c[0..4]);
            out.extend_from_slice(&(nix as u32).to_le_bytes());
            out.extend_from_slice(&c[8..24]);
            n += 1;
        }
        if let Some(dst) = find_mut(streams, "PrimitiveGuids/Data") {
            *dst = out;
        }
        set_header(streams, "PrimitiveGuids", n);
    }
    // 6. text side streams
    text_side_stream(
        streams,
        "UniqueIDPrimitiveInformation",
        &d,
        rm,
        &|k| (k == "PRIMITIVEINDEX").then(|| "PRIMITIVEOBJECTID".to_string()),
        None,
    )?;
    text_side_stream(streams, "CustomShapes", &d, rm, &|_| None, Some(b"Pad"))?;
    text_side_stream(streams, "CustomMaskShapes", &d, rm, &|_| None, Some(b"Pad"))?;
    text_side_stream(
        streams,
        CUSTOM_RELIEFS,
        &d,
        rm,
        &|k| (k == "PRIMITIVEINDEX").then(|| "OBJECTID".to_string()),
        None,
    )?;
    text_side_stream(
        streams,
        "SharedUnion",
        &d,
        rm,
        &|k| {
            if k == "PRIMITIVEINDEX" {
                return Some("OBJECTID".to_string());
            }
            let n = k.strip_prefix("REF")?.strip_suffix("INDEX")?;
            (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| format!("REF{n}OBJID"))
        },
        None,
    )?;
    let violations: Vec<String> = streams
        .iter()
        .map(|(n, _)| stem(n).to_string())
        .filter(|s| is_violation(s))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for v in violations {
        text_side_stream(
            streams,
            &v,
            &d,
            rm,
            &|k| {
                let n = k.strip_prefix("PRIM")?.strip_suffix("INDEX")?;
                Some(format!("PRIM{n}ID"))
            },
            None,
        )?;
    }
    // 7. PrimitiveParameters: groups of the removed components go, the others are renumbered
    if let Some(data) = find(streams, "PrimitiveParameters/Data").cloned() {
        let fr = text_frames(&data, "PrimitiveParameters")?;
        let mut out = Vec::with_capacity(data.len());
        let mut groups = 0usize;
        let mut i = 0usize;
        while i < fr.len() {
            let (s, e) = fr[i];
            let body = &data[s + 4..e];
            let ps = pairs(body);
            if value(body, &ps, "PRIMITIVEID").is_none() {
                out.extend_from_slice(&data[s..e]);
                i += 1;
                continue;
            }
            let count = value(body, &ps, "COUNT")
                .and_then(index_of)
                .unwrap_or(0)
                .min(fr.len() - i - 1);
            let id = ps.iter().find(|(k, _, _)| k == "ID");
            let ix = id
                .and_then(|(_, vs, ve)| body[*vs..*ve].strip_prefix(b"Component#"))
                .and_then(index_of);
            let (Some((_, vs, ve)), Some(ix)) = (id, ix) else {
                return Err(err(
                    "the board file's stream PrimitiveParameters has a group that names no component – nothing can be removed from this file yet",
                ));
            };
            match shift(&rm.comps, ix) {
                None => {}
                Some(nix) => {
                    groups += 1;
                    if nix == ix {
                        out.extend_from_slice(&data[s..e]);
                    } else {
                        out.extend(framed_text(&apply(
                            body,
                            vec![(*vs, *ve, format!("Component#{nix}"))],
                        )));
                    }
                    for (rs, re) in &fr[i + 1..i + 1 + count] {
                        out.extend_from_slice(&data[*rs..*re]);
                    }
                }
            }
            i += 1 + count;
        }
        if let Some(dst) = find_mut(streams, "PrimitiveParameters/Data") {
            *dst = out;
        }
        set_header(streams, "PrimitiveParameters", groups);
    }
    // 8. PadViaCacheLibraryLinksSection
    if let Some(data) = find(streams, "PadViaCacheLibraryLinksSection/Data").cloned() {
        let st = "PadViaCacheLibraryLinksSection";
        if data.len() % 10 != 0 {
            return Err(err(format!(
                "the board file's stream {st} cannot be read – nothing can be removed from this file yet"
            )));
        }
        let mut out = Vec::with_capacity(data.len());
        let mut n = 0usize;
        for c in data.chunks(10) {
            let ix = u32_le(c, 1).unwrap_or(0);
            let nix = match c[5] {
                2 => match shift(&d.pads, ix) {
                    Some(x) => x,
                    None => continue,
                },
                3 => match shift(&d.vias, ix) {
                    Some(x) => x,
                    None => continue,
                },
                k => {
                    return Err(err(format!(
                    "the board file's stream {st} names an object kind this version does not know ({k}) – nothing can be removed from this file yet"
                )))
                }
            };
            out.push(c[0]);
            out.extend_from_slice(&(nix as u32).to_le_bytes());
            out.extend_from_slice(&c[5..10]);
            n += 1;
        }
        if let Some(dst) = find_mut(streams, "PadViaCacheLibraryLinksSection/Data") {
            *dst = out;
        }
        set_header(streams, st, n);
    }
    // 9. DrillManager: the pad lists of its tools
    if let Some(data) = find(streams, "DrillManager/Data").cloned() {
        if !data.is_empty() {
            let bad = || {
                err("the board file's stream DrillManager cannot be read – nothing can be removed from this file yet")
            };
            let tools = u32_le(&data, 4).ok_or_else(bad)?;
            let mut out = data[..8].to_vec();
            let mut o = 8usize;
            for _ in 0..tools {
                let ln = u32_le(&data, o).ok_or_else(bad)?;
                let name_end = o + 4 + ln;
                out.extend_from_slice(data.get(o..name_end).ok_or_else(bad)?);
                o = name_end;
                let np = u32_le(&data, o).ok_or_else(bad)?;
                let mut pads = Vec::new();
                for k in 0..np {
                    let p = u32_le(&data, o + 4 + 4 * k).ok_or_else(bad)?;
                    if let Some(x) = shift(&d.pads, p) {
                        pads.push(x as u32);
                    }
                }
                o += 4 + 4 * np;
                out.extend_from_slice(&(pads.len() as u32).to_le_bytes());
                for p in pads {
                    out.extend_from_slice(&p.to_le_bytes());
                }
                let nv = u32_le(&data, o).ok_or_else(bad)?;
                let mut vias = Vec::new();
                for k in 0..nv {
                    let v = u32_le(&data, o + 4 + 4 * k).ok_or_else(bad)?;
                    if let Some(x) = shift(&d.vias, v) {
                        vias.push(x as u32);
                    }
                }
                o += 4 + 4 * nv;
                out.extend_from_slice(&(vias.len() as u32).to_le_bytes());
                for v in vias {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            out.extend_from_slice(data.get(o..).ok_or_else(bad)?);
            if let Some(dst) = find_mut(streams, "DrillManager/Data") {
                *dst = out;
            }
        }
    }
    // 10. Dimensions6: references to objects by record index; one to a removed object becomes a free point
    if let Some(data) = find(streams, "Dimensions6/Data").cloned() {
        let gone = crate::pcbwrite_dims::Gone {
            numbers: &rm.numbers,
            arcs: &d.arcs,
            pads: &d.pads,
            tracks: &d.tracks,
            vias: &d.vias,
        };
        let mut out = Vec::with_capacity(data.len());
        let (mut i, mut record) = (0usize, 0usize);
        while i + 6 <= data.len() {
            let n = u32_le(&data, i + 2).unwrap_or(0);
            let e = i + 6 + n;
            let Some(body) = data.get(i + 6..e) else {
                return Err(err("Dimensions6: a record ends early"));
            };
            let ps = pairs(body);
            for (k, vs, ve) in &ps {
                let r = (k.strip_prefix("REFERENCE")).and_then(|x| x.strip_suffix("PRIM"));
                let (Some(r), Some(_)) = (r, index_of(&body[*vs..*ve])) else {
                    continue;
                };
                let kind = value(body, &ps, &format!("REFERENCE{r}OBJECTID")).unwrap_or(b"");
                if !matches!(kind, b"1" | b"2" | b"3" | b"4") {
                    return Err(err(format!(
                        "the board file's stream Dimensions6 has a dimension attached to an object kind this version does not know ({}) – nothing can be removed from this file yet",
                        String::from_utf8_lossy(kind)
                    )));
                }
            }
            match crate::pcbwrite_dims::renumbered_body(body, record, &gone) {
                None => out.extend_from_slice(&data[i..e]),
                Some(t) => {
                    out.extend_from_slice(&data[i..i + 2]);
                    out.extend_from_slice(&(t.len() as u32).to_le_bytes());
                    out.extend(t);
                }
            }
            i = e;
            record += 1;
        }
        if i != data.len() {
            return Err(err("Dimensions6: a record ends early"));
        }
        if let Some(dst) = find_mut(streams, "Dimensions6/Data") {
            *dst = out;
        }
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(kind: u8, net: u16, comp: u16, tail: &[u8]) -> Vec<u8> {
        let mut body = vec![1u8, 0, 0];
        body.extend_from_slice(&net.to_le_bytes());
        body.extend_from_slice(&0xffffu16.to_le_bytes());
        body.extend_from_slice(&comp.to_le_bytes());
        body.extend_from_slice(tail);
        let mut r = vec![kind];
        r.extend_from_slice(&(body.len() as u32).to_le_bytes());
        r.extend(body);
        r
    }

    fn pad(net: u16, comp: u16) -> Vec<u8> {
        let mut r = vec![2u8];
        for name in [b"1".as_slice(), b"", b"", b""] {
            r.extend_from_slice(&(name.len() as u32).to_le_bytes());
            r.extend_from_slice(name);
        }
        let mut g = vec![1u8, 0, 0];
        g.extend_from_slice(&net.to_le_bytes());
        g.extend_from_slice(&0xffffu16.to_le_bytes());
        g.extend_from_slice(&comp.to_le_bytes());
        g.extend_from_slice(&[0u8; 20]);
        r.extend_from_slice(&(g.len() as u32).to_le_bytes());
        r.extend(g);
        r.extend_from_slice(&0u32.to_le_bytes());
        r
    }

    fn region(net: u16, comp: u16, props: &str) -> Vec<u8> {
        let mut tail = vec![0u8; 9];
        tail.extend_from_slice(&(props.len() as u32).to_le_bytes());
        tail.extend_from_slice(props.as_bytes());
        tail.extend_from_slice(&0u32.to_le_bytes());
        bin(11, net, comp, &tail)
    }

    fn text(s: &str) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        framed_text(&b)
    }

    fn hdr(n: u32) -> Vec<u8> {
        n.to_le_bytes().to_vec()
    }

    fn file() -> Vec<(String, Vec<u8>)> {
        let cat = |v: Vec<Vec<u8>>| v.concat();
        vec![
            (
                "/Nets6/Data".into(),
                cat(vec![text("|NAME=A"), text("|NAME=B"), text("|NAME=C")]),
            ),
            ("/Nets6/Header".into(), hdr(3)),
            (
                "/Components6/Data".into(),
                cat(vec![
                    text("|UNIQUEID=U0"),
                    text("|UNIQUEID=U1"),
                    text("|UNIQUEID=U2"),
                ]),
            ),
            ("/Components6/Header".into(), hdr(3)),
            (
                "/Pads6/Data".into(),
                cat(vec![pad(0, 0), pad(1, 1), pad(2, 2), pad(1, 0xffff)]),
            ),
            ("/Pads6/Header".into(), hdr(4)),
            (
                "/Tracks6/Data".into(),
                cat(vec![
                    bin(4, 0xffff, 1, &[7; 8]),
                    bin(4, 1, 0xffff, &[8; 8]),
                    bin(4, 2, 2, &[9; 8]),
                ]),
            ),
            ("/Tracks6/Header".into(), hdr(3)),
            (
                "/Vias6/Data".into(),
                cat(vec![bin(3, 1, 1, &[1; 4]), bin(3, 2, 2, &[2; 4])]),
            ),
            ("/Vias6/Header".into(), hdr(2)),
            (
                "/Regions6/Data".into(),
                cat(vec![
                    region(1, 0xffff, "|PADINDEX=2|KIND=0"),
                    region(2, 0xffff, "|KIND=0|PADINDEX=3"),
                    region(2, 0xffff, "|KIND=0"),
                ]),
            ),
            ("/Regions6/Header".into(), hdr(3)),
            (
                "/ShapeBasedRegions6/Data".into(),
                cat(vec![
                    region(1, 0xffff, "|PADINDEX=2|KIND=0"),
                    region(2, 0xffff, "|KIND=0|PADINDEX=3"),
                    region(2, 0xffff, "|KIND=0"),
                ]),
            ),
            ("/ShapeBasedRegions6/Header".into(), hdr(3)),
            (
                "/Polygons6/Data".into(),
                cat(vec![
                    text("|NAME=P0|NET=1|LAYER=TOP"),
                    text("|NAME=P1|NET=2"),
                ]),
            ),
            ("/Polygons6/Header".into(), hdr(2)),
            ("/PrimitiveGuids/Data".into(), {
                let mut v = Vec::new();
                for (k, i) in [
                    (0x0208u32, 0u32),
                    (0x0208, 1),
                    (0x0208, 2),
                    (0x0309, 0),
                    (0x0309, 1),
                    (0x0309, 2),
                    (0x0E02, 0),
                    (0x0E02, 1),
                    (0x0E02, 2),
                    (0x0E02, 3),
                    (0x0F03, 0),
                    (0x0F03, 1),
                    (0x1004, 0),
                    (0x1004, 1),
                    (0x1004, 2),
                    (0x0116, 5),
                ] {
                    v.extend_from_slice(&k.to_le_bytes());
                    v.extend_from_slice(&i.to_le_bytes());
                    v.extend_from_slice(&[(k as u8) ^ (i as u8); 16]);
                }
                v
            }),
            ("/PrimitiveGuids/Header".into(), hdr(16)),
            (
                "/UniqueIDPrimitiveInformation/Data".into(),
                cat(vec![
                    text("|PRIMITIVEINDEX=0|PRIMITIVEOBJECTID=Pad|UNIQUEID=AA"),
                    text("|PRIMITIVEINDEX=1|PRIMITIVEOBJECTID=Pad|UNIQUEID=BB"),
                    text("|PRIMITIVEINDEX=2|PRIMITIVEOBJECTID=Pad|UNIQUEID=CC"),
                    text("|PRIMITIVEINDEX=1|PRIMITIVEOBJECTID=Via|UNIQUEID=DD"),
                ]),
            ),
            ("/UniqueIDPrimitiveInformation/Header".into(), hdr(4)),
            (
                "/PrimitiveParameters/Data".into(),
                cat(vec![
                    text("|PRIMITIVEID=U0|ID=Component#0|VARIANTGUID=|COUNT=1"),
                    text("|NAME=a|VALUE=b"),
                    text("|PRIMITIVEID=U1|ID=Component#1|VARIANTGUID=|COUNT=2"),
                    text("|NAME=c|VALUE=d"),
                    text("|NAME=e|VALUE=f"),
                    text("|PRIMITIVEID=U2|ID=Component#2|VARIANTGUID=|COUNT=0"),
                ]),
            ),
            ("/PrimitiveParameters/Header".into(), hdr(3)),
            ("/PadViaCacheLibraryLinksSection/Data".into(), {
                let mut v = Vec::new();
                for (ix, kind) in [(0u32, 2u8), (1, 2), (2, 2), (3, 2), (0, 3), (1, 3)] {
                    v.push(0);
                    v.extend_from_slice(&ix.to_le_bytes());
                    v.push(kind);
                    v.extend_from_slice(&(ix + 40).to_le_bytes());
                }
                v
            }),
            ("/PadViaCacheLibraryLinksSection/Header".into(), hdr(6)),
            ("/DrillManager/Data".into(), {
                let mut v = (-1i32).to_le_bytes().to_vec();
                v.extend_from_slice(&1u32.to_le_bytes());
                v.extend_from_slice(&2u32.to_le_bytes());
                v.extend_from_slice(b"T1");
                v.extend_from_slice(&3u32.to_le_bytes());
                for p in [0u32, 1, 3] {
                    v.extend_from_slice(&p.to_le_bytes());
                }
                v.extend_from_slice(&1u32.to_le_bytes());
                v.extend_from_slice(&1u32.to_le_bytes());
                v.extend_from_slice(&[9, 9, 9, 9]);
                v
            }),
            ("/Dimensions6/Data".into(), {
                let mut b =
                    b"|REFERENCE0PRIM=3|REFERENCE0OBJECTID=2|REFERENCE1PRIM=2|REFERENCE1OBJECTID=4"
                        .to_vec();
                b.push(0);
                let mut v = vec![1u8, 0];
                v.extend_from_slice(&(b.len() as u32).to_le_bytes());
                v.extend(b);
                v
            }),
            ("/LettersGeometry/PrimIndexes".into(), {
                let mut v = 1u32.to_le_bytes().to_vec();
                v.extend_from_slice(&13u32.to_le_bytes());
                v.extend_from_slice(&0u32.to_le_bytes());
                v.extend_from_slice(&0u32.to_le_bytes());
                v
            }),
            ("/Connections6/Data".into(), Vec::new()),
            ("/Connections6/Header".into(), hdr(0)),
        ]
    }

    fn get<'a>(s: &'a [(String, Vec<u8>)], k: &str) -> &'a [u8] {
        find(s, k).map(|v| v.as_slice()).unwrap_or(&[])
    }

    fn texts(d: &[u8]) -> Vec<String> {
        text_frames(d, "t")
            .unwrap()
            .into_iter()
            .map(|(s, e)| String::from_utf8_lossy(&d[s + 4..e - 1]).to_string())
            .collect()
    }

    fn rm(comps: &[usize], nets: &[usize]) -> Removal {
        Removal {
            comps: comps.iter().copied().collect(),
            nets: nets.iter().copied().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_removed_component_takes_its_records_and_the_rest_is_renumbered() {
        let mut s = file();
        let d = remove_from_streams(&mut s, &rm(&[1], &[])).unwrap();
        assert_eq!(d.pads, [1].into());
        assert_eq!(d.tracks, [0].into());
        // the custom shape region of pad 1 (PADINDEX 2) goes with it, in both streams
        assert_eq!(d.regions, [0].into());
        assert_eq!(
            texts(get(&s, "Components6/Data")),
            ["|UNIQUEID=U0", "|UNIQUEID=U2"]
        );
        assert_eq!(get(&s, "Components6/Header"), hdr(2));
        assert_eq!(get(&s, "Pads6/Header"), hdr(3));
        assert_eq!(get(&s, "Tracks6/Header"), hdr(2));
        assert_eq!(get(&s, "Regions6/Header"), hdr(2));
        assert_eq!(get(&s, "ShapeBasedRegions6/Header"), hdr(2));
        // pads: components 0, 2 → 1, free; nets untouched
        let pads = get(&s, "Pads6/Data");
        let fr = block_frames(pads, 6, "p").unwrap();
        let comps: Vec<u16> = fr
            .iter()
            .map(|(a, b)| {
                let r = &pads[*a..*b];
                u16_le(r, head_at(r, true).unwrap() + 7).unwrap()
            })
            .collect();
        assert_eq!(comps, [0, 1, 0xffff]);
        // the track of component 2 now names component 1
        let tr = get(&s, "Tracks6/Data");
        let fr = bin_frames(tr, "t").unwrap();
        assert_eq!(u16_le(&tr[fr[1].0..], 12), Some(1));
        assert_eq!(u16_le(&tr[fr[1].0..], 8), Some(2));
        // the via of the removed component goes with it (Q-096 phase 5; before: it stayed as a free via); the
        // other one follows its component
        let vias = get(&s, "Vias6/Data");
        let fr = bin_frames(vias, "v").unwrap();
        assert_eq!(fr.len(), 1);
        assert_eq!(u16_le(&vias[fr[0].0..], 12), Some(1));
        assert_eq!(get(&s, "Vias6/Header"), hdr(1));
        assert_eq!(d.vias, [0].into());
        // the region of pad 2 (PADINDEX 3) names pad 1 (PADINDEX 2) now, lengths refreshed
        for st in ["Regions6/Data", "ShapeBasedRegions6/Data"] {
            let rg = get(&s, st);
            let fr = bin_frames(rg, "r").unwrap();
            assert_eq!(fr.len(), 2);
            assert_eq!(region_pad(&rg[fr[0].0..fr[0].1]).map(|x| x.2), Some(1));
        }
        // guids: net entries stay, component 1 gone, pad 1 gone, track 0 gone, the unknown kind untouched
        let g = get(&s, "PrimitiveGuids/Data");
        let ents: Vec<(u32, u32)> = g
            .chunks(24)
            .map(|c| (u32_le(c, 0).unwrap() as u32, u32_le(c, 4).unwrap() as u32))
            .collect();
        assert_eq!(
            ents,
            [
                (0x0208, 0),
                (0x0208, 1),
                (0x0208, 2),
                (0x0309, 0),
                (0x0309, 1),
                (0x0E02, 0),
                (0x0E02, 1),
                (0x0E02, 2),
                (0x0F03, 0),
                (0x1004, 0),
                (0x1004, 1),
                (0x0116, 5)
            ]
        );
        // the guid of an entry travels with it (component 2 → 1, via 1 → 0)
        assert_eq!(g[4 * 24 + 8], (0x09u8) ^ 2);
        assert_eq!(g[8 * 24 + 8], (0x03u8) ^ 1);
        assert_eq!(get(&s, "PrimitiveGuids/Header"), hdr(12));
        assert_eq!(
            texts(get(&s, "UniqueIDPrimitiveInformation/Data")),
            [
                "|PRIMITIVEINDEX=0|PRIMITIVEOBJECTID=Pad|UNIQUEID=AA",
                "|PRIMITIVEINDEX=1|PRIMITIVEOBJECTID=Pad|UNIQUEID=CC",
                "|PRIMITIVEINDEX=0|PRIMITIVEOBJECTID=Via|UNIQUEID=DD"
            ]
        );
        assert_eq!(get(&s, "UniqueIDPrimitiveInformation/Header"), hdr(3));
        assert_eq!(
            texts(get(&s, "PrimitiveParameters/Data")),
            [
                "|PRIMITIVEID=U0|ID=Component#0|VARIANTGUID=|COUNT=1",
                "|NAME=a|VALUE=b",
                "|PRIMITIVEID=U2|ID=Component#1|VARIANTGUID=|COUNT=0"
            ]
        );
        assert_eq!(get(&s, "PrimitiveParameters/Header"), hdr(2));
        let l = get(&s, "PadViaCacheLibraryLinksSection/Data");
        let ents: Vec<(usize, u8, usize)> = l
            .chunks(10)
            .map(|c| (u32_le(c, 1).unwrap(), c[5], u32_le(c, 6).unwrap()))
            .collect();
        assert_eq!(ents, [(0, 2, 40), (1, 2, 42), (2, 2, 43), (0, 3, 41)]);
        assert_eq!(get(&s, "PadViaCacheLibraryLinksSection/Header"), hdr(4));
        // drill manager: pads 0, 1, 3 → 0, 2; via 1 → 0 (via 0 went with its component); the tail stays
        let dm = get(&s, "DrillManager/Data");
        assert_eq!(u32_le(dm, 14), Some(2));
        assert_eq!(u32_le(dm, 18), Some(0));
        assert_eq!(u32_le(dm, 22), Some(2));
        assert_eq!(u32_le(dm, 26), Some(1));
        assert_eq!(u32_le(dm, 30), Some(0));
        assert_eq!(&dm[dm.len() - 4..], [9, 9, 9, 9]);
        // the dimension follows pad 3 → 2 and track 2 → 1
        let dims = get(&s, "Dimensions6/Data");
        assert_eq!(
            String::from_utf8_lossy(&dims[6..dims.len() - 1]),
            "|REFERENCE0PRIM=2|REFERENCE0OBJECTID=2|REFERENCE1PRIM=1|REFERENCE1OBJECTID=4"
        );
        assert_eq!(u32_le(dims, 2), Some(dims.len() - 6));
    }

    #[test]
    fn a_removed_net_leaves_its_copper_without_a_net_and_shifts_the_later_ones() {
        let mut s = file();
        let before = s.clone();
        let d = remove_from_streams(&mut s, &rm(&[], &[1])).unwrap();
        assert_eq!(d, Dropped::default());
        assert_eq!(texts(get(&s, "Nets6/Data")), ["|NAME=A", "|NAME=C"]);
        assert_eq!(get(&s, "Nets6/Header"), hdr(2));
        let pads = get(&s, "Pads6/Data");
        let nets: Vec<u16> = block_frames(pads, 6, "p")
            .unwrap()
            .iter()
            .map(|(a, b)| {
                let r = &pads[*a..*b];
                u16_le(r, head_at(r, true).unwrap() + 3).unwrap()
            })
            .collect();
        assert_eq!(nets, [0, 0xffff, 1, 0xffff]);
        let tr = get(&s, "Tracks6/Data");
        let nets: Vec<u16> = bin_frames(tr, "t")
            .unwrap()
            .iter()
            .map(|(a, _)| u16_le(&tr[*a..], 8).unwrap())
            .collect();
        assert_eq!(nets, [0xffff, 0xffff, 1]);
        // a pour of the removed net loses its key, a later net is renumbered
        assert_eq!(
            texts(get(&s, "Polygons6/Data")),
            ["|NAME=P0|LAYER=TOP", "|NAME=P1|NET=1"]
        );
        let g = get(&s, "PrimitiveGuids/Data");
        let nets: Vec<u32> = g
            .chunks(24)
            .filter(|c| u32_le(c, 0) == Some(0x0208))
            .map(|c| u32_le(c, 4).unwrap() as u32)
            .collect();
        assert_eq!(nets, [0, 1]);
        // nothing that names no net changed
        for k in [
            "Components6/Data",
            "UniqueIDPrimitiveInformation/Data",
            "PrimitiveParameters/Data",
            "DrillManager/Data",
            "Dimensions6/Data",
            "PadViaCacheLibraryLinksSection/Data",
        ] {
            assert_eq!(get(&s, k), get(&before, k), "{k}");
        }
    }

    #[test]
    fn the_first_and_the_last_index_and_several_at_once() {
        let mut s = file();
        // (the dimension of the file is attached to a track of component 2)
        s.retain(|(n, _)| !n.starts_with("/Dimensions6"));
        remove_from_streams(&mut s, &rm(&[0, 2], &[0, 2])).unwrap();
        assert_eq!(texts(get(&s, "Components6/Data")), ["|UNIQUEID=U1"]);
        assert_eq!(texts(get(&s, "Nets6/Data")), ["|NAME=B"]);
        let pads = get(&s, "Pads6/Data");
        let heads: Vec<(u16, u16)> = block_frames(pads, 6, "p")
            .unwrap()
            .iter()
            .map(|(a, b)| {
                let r = &pads[*a..*b];
                let h = head_at(r, true).unwrap();
                (u16_le(r, h + 3).unwrap(), u16_le(r, h + 7).unwrap())
            })
            .collect();
        assert_eq!(heads, [(0, 0), (0, 0xffff)]);
        assert_eq!(
            texts(get(&s, "PrimitiveParameters/Data")),
            [
                "|PRIMITIVEID=U1|ID=Component#0|VARIANTGUID=|COUNT=2",
                "|NAME=c|VALUE=d",
                "|NAME=e|VALUE=f"
            ]
        );
    }

    #[test]
    fn an_unknown_or_a_filled_unknown_stream_refuses_by_its_name_and_changes_nothing() {
        let mut s = file();
        s.push(("/Mystery6/Data".into(), vec![1, 2, 3]));
        let before = s.clone();
        let e = remove_from_streams(&mut s, &rm(&[1], &[])).unwrap_err();
        assert!(e.to_string().contains("Mystery6"), "{e}");
        assert_eq!(s, before);
        let mut s = file();
        s.push(("/ViaInstancing/Data".into(), vec![0; 40]));
        s.push(("/ViaInstancing/Header".into(), hdr(2)));
        let e = refusal(&s).unwrap();
        assert!(
            e.contains("ViaInstancing") && e.contains("not empty"),
            "{e}"
        );
        // empty: fine
        let mut s = file();
        s.push(("/ViaInstancing/Data".into(), Vec::new()));
        s.push(("/ViaInstancing/Header".into(), hdr(0)));
        s.push(("/SimbeorCacheSection/Data".into(), vec![0; 5]));
        s.push(("/SimbeorCacheSection/Header".into(), hdr(0)));
        assert_eq!(refusal(&s), None);
    }

    #[test]
    fn letters_geometry_tied_to_another_kind_than_a_dimension_refuses() {
        let mut s = file();
        let lg = find_mut(&mut s, "LettersGeometry/PrimIndexes").unwrap();
        lg[4..8].copy_from_slice(&5u32.to_le_bytes());
        let e = refusal(&s).unwrap();
        assert!(e.contains("LettersGeometry/PrimIndexes"), "{e}");
    }

    #[test]
    fn a_dimension_of_an_arc_follows_its_new_number_and_comes_off_without_it() {
        let mut s = file();
        let arcs = [1, 0xffff, 2].map(|c| bin(1, 0xffff, c, &[0; 4])).concat();
        s.push(("/Arcs6/Data".into(), arcs));
        s.push(("/Arcs6/Header".into(), hdr(3)));
        let dims = find_mut(&mut s, "Dimensions6/Data").unwrap();
        let record = text("|REFERENCE0PRIM=2|REFERENCE0OBJECTID=1");
        *dims = [vec![3u8, 0], record].concat();
        let mut other = s.clone();
        remove_from_streams(&mut s, &rm(&[1], &[])).unwrap();
        let dims = get(&s, "Dimensions6/Data");
        assert!(String::from_utf8_lossy(dims).contains("|REFERENCE0PRIM=1|"));
        remove_from_streams(&mut other, &rm(&[2], &[])).unwrap();
        let dims = String::from_utf8_lossy(get(&other, "Dimensions6/Data"));
        assert!(dims.contains("|REFERENCE0PRIM=-1|REFERENCE0OBJECTID=-1"));
    }

    #[test]
    fn a_dimension_attached_to_a_removed_pad_keeps_a_free_point() {
        let mut s = file();
        // pad 3 is free; make the dimension name pad 2 (component 2) and remove that component, track 2 goes too
        let dims = find_mut(&mut s, "Dimensions6/Data").unwrap();
        let at = dims
            .windows(16)
            .position(|w| w == b"REFERENCE0PRIM=3")
            .unwrap();
        dims[at + 15] = b'2';
        remove_from_streams(&mut s, &rm(&[2], &[])).unwrap();
        let dims = get(&s, "Dimensions6/Data");
        assert_eq!(
            String::from_utf8_lossy(&dims[6..dims.len() - 1]),
            "|REFERENCE0PRIM=-1|REFERENCE0OBJECTID=-1|REFERENCE1PRIM=-1|REFERENCE1OBJECTID=-1"
        );
        assert_eq!(u32_le(dims, 2), Some(dims.len() - 6));
    }

    #[test]
    fn a_dimension_attached_to_an_unknown_kind_refuses_and_changes_nothing() {
        let mut s = file();
        let dims = find_mut(&mut s, "Dimensions6/Data").unwrap();
        let at = dims
            .windows(20)
            .position(|w| w == b"REFERENCE0OBJECTID=2")
            .unwrap();
        dims[at + 19] = b'9';
        let before = s.clone();
        let e = remove_from_streams(&mut s, &rm(&[2], &[])).unwrap_err();
        assert!(e.to_string().contains("an object kind this version"), "{e}");
        assert_eq!(s, before);
    }

    #[test]
    fn twin_streams_that_disagree_refuse() {
        let mut s = file();
        let sb = find_mut(&mut s, "ShapeBasedRegions6/Data").unwrap();
        let first = bin_frames(sb, "r").unwrap()[0];
        sb.drain(first.0..first.1);
        let e = remove_from_streams(&mut s, &rm(&[1], &[])).unwrap_err();
        assert!(
            e.to_string()
                .contains("Regions6 and ShapeBasedRegions6 disagree"),
            "{e}"
        );
    }

    #[test]
    fn a_side_stream_with_an_unknown_kind_name_refuses_and_union_records_follow() {
        let mut s = file();
        s.push((
            "/SharedUnion/Data".into(),
            [
                text("|OBJECTID=Pad|PRIMITIVEINDEX=2|REF0OBJID=Region|REF0INDEX=1|REF1OBJID=Via|REF1INDEX=1"),
                text("|OBJECTID=Pad|PRIMITIVEINDEX=1"),
            ]
            .concat(),
        ));
        s.push(("/SharedUnion/Header".into(), hdr(2)));
        s.push((
            "/TViaUnderSMDViolation/Data".into(),
            [
                text("|PRIM1ID=Pad|PRIM1INDEX=3|PRIM2ID=Via|PRIM2INDEX=0"),
                text("|PRIM1ID=Pad|PRIM1INDEX=3|PRIM2ID=Via|PRIM2INDEX=1"),
            ]
            .concat(),
        ));
        s.push(("/TViaUnderSMDViolation/Header".into(), hdr(2)));
        let mut ok = s.clone();
        remove_from_streams(&mut ok, &rm(&[1], &[])).unwrap();
        assert_eq!(
            texts(get(&ok, "SharedUnion/Data")),
            ["|OBJECTID=Pad|PRIMITIVEINDEX=1|REF0OBJID=Region|REF0INDEX=0|REF1OBJID=Via|REF1INDEX=0"]
        );
        assert_eq!(get(&ok, "SharedUnion/Header"), hdr(1));
        // the violation of the via that went with component 1 goes; the other one follows pad 3 → 2, via 1 → 0
        assert_eq!(
            texts(get(&ok, "TViaUnderSMDViolation/Data")),
            ["|PRIM1ID=Pad|PRIM1INDEX=2|PRIM2ID=Via|PRIM2INDEX=0"]
        );
        assert_eq!(get(&ok, "TViaUnderSMDViolation/Header"), hdr(1));
        let su = find_mut(&mut s, "SharedUnion/Data").unwrap();
        let at = su.windows(12).position(|w| w == b"OBJECTID=Pad").unwrap();
        su[at + 9..at + 12].copy_from_slice(b"Zap");
        let e = remove_from_streams(&mut s, &rm(&[1], &[])).unwrap_err();
        assert!(
            e.to_string().contains("SharedUnion") && e.to_string().contains("Zap"),
            "{e}"
        );
    }
}
