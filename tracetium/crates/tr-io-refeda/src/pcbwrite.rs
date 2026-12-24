//! PcbDoc writer v1 (R3, clean room; v0 = moves only): writes an edited board back into a copy of its source file by PATCHING the
//! records of changed objects. Every stream that holds no changed object is copied byte for byte from the template; a
//! board without changes is written stream-identical.
//!
//! Supported edits: components moved and / or rotated (with every primitive they own: pads, tracks, arcs, fills,
//! regions, texts, 3D bodies) and free pads, tracks, arcs, vias, fills, regions, texts moved; since v1 also ADDED
//! tracks and vias (a copy of a free record of the same file with layer / net / geometry replaced) and DELETED free
//! tracks and vias (record dropped; `Tracks6` / `Vias6` headers, `PrimitiveGuids` and `UniqueIDPrimitiveInformation`
//! renumbered). Since v3 (PCB Properties panel) also width / layer / net of FREE tracks, width / radius / layer / net
//! of free arcs and diameter / hole / net of vias (patched in place; the net must exist in the file). Since v4 also
//! text strings (a component's designator / comment typed in Properties, a free text): the `Texts6` string block is
//! replaced and the text's `WideStrings6` entry rewritten. Since v5 (QUEUE Q-071) also the snap grids of the board
//! record (`GR<n>_…` pairs of `Board6`, see `pcbgrid`) and added free pads copied from any pad record of the file or
//! written fresh (with their `UniqueIDPrimitiveInformation` / `PrimitiveGuids` entries).
//! Since v6 (QUEUE Q-044) also the net of a COMPONENT's pad (net index patched in place), the schematic link of a
//! component (`SOURCEUNIQUEID` / `SOURCEHIERARCHICALPATH`) and the name of a net (`Nets6` `NAME`; every primitive
//! keeps its net index). Since v7 (QUEUE Q-043) also
//! edited polygon pours (`patch_polygon_records`) and the board shape (`patch_outline`).
//! Since v8 (QUEUE Q-044) also components PLACED FROM A FOOTPRINT – by an Engineering Change
//! Order – and not only plain copies of a file component: the footprint's primitives come from the records of the
//! library footprint kept with the component (`tr_model::FootprintRecords`, transplanted with the component index,
//! the nets and the move / turn / flip of the component; a region's shape-based twin is made from its plain record)
//! or from a component of the same file with that footprint; the component's own designator / comment strings are
//! new stroke text records wherever they sit; the `Components6` record is the template's with the model's source
//! keys, or a new one for a library footprint (key names of the reference files; what the reference tool makes of
//! it is UNVERIFIED). Since Q-096 phase 5 the 3D bodies and vias of a library footprint are transplanted too (see
//! [`Donors`]; the embedded models the bodies name are appended to `Models`).
//! Anything else
//! (component primitives' widths, fill mode / connect style of polygons, …) is refused
//! with [`crate::Error::Format`]. After a save with added / deleted records the file reads back with other
//! object ids (reading order) – the self-check compares by value then, and the editor reloads the board.
//! Self-check: the written file is read back and must equal the edited board object for object, else nothing is
//! replaced.
//!
//! Record layouts used (observed on the corpus, see the reader for the same offsets):
//! - binary streams: `type u8 | u32 len | body`; coordinates are i32 in RefEDA units (1e-4 mil) – tracks 13/17/21/25,
//!   arcs + vias 13/17 (arc angles f64 25/33), fills 13/17/21/25 (rotation f64 29).
//! - `Pads6`: `type u8` + 6 × (`u32 len | block`), position in block 4 at 13/17, rotation f64 at 52. `Texts6`:
//!   `type u8 | u32 len | geometry | u32 len | string`, position at 13/17, rotation f64 at 27 of the geometry.
//! - `Components6`: `u32 len | |K=V| text` – `X` / `Y` as "1234.5678mil", `ROTATION` as " 9.00000000000000E+0001".
//! - `Regions6` / `ComponentBodies6`: 18-byte head, `u32 len | props`, then rings `u32 n | n × (f64 x, f64 y)`.
//!   `ShapeBasedRegions6` / `ShapeBasedComponentBodies6` hold the SAME records in the same order (props equal on the
//!   whole corpus) with the outer ring as `u32 n | (n + 1) × 37-byte vertex` (u8 is-arc, i32 x, y, cx, cy, i32 radius,
//!   f64 start, end angle – corpus, Q-109) and the holes in the plain f64 form. A record with `ISSHAPEBASED=TRUE` keeps
//!   true arcs there while `Regions6` holds its outline flattened. Bodies carry `MODEL.2D.X` / `.Y` / `MODEL.3D.ROTZ`.
use crate::pcbdoc::{read_pcbdoc_bytes, read_pcbdoc_mapped, Rec};
use std::collections::HashMap;
use std::io::Read;
use tr_model::units::{from_refeda, norm_deg, to_refeda};
use tr_model::{Angle, Board, BoardBuilder, Coord, Point};

/// What the writer did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PcbWriteStats {
    /// Records patched.
    pub patched: usize,
    /// Streams rebuilt (all others copied unchanged).
    pub streams: Vec<String>,
    /// Records added (tracks, vias) – since writer v1.
    pub added: usize,
    /// Records dropped (tracks, vias) – since writer v1.
    pub deleted: usize,
}

impl PcbWriteStats {
    /// The file got new / fewer records: object ids of a re-read differ from the editor's (reload after saving).
    pub fn structural(&self) -> bool {
        self.added + self.deleted > 0
    }
}

/// PrimitiveGuids record kinds (u32 at the start of each 24-byte entry; corpus: identical on every board).
const GUID_KIND_TRACK: u32 = 0x1004;
const GUID_KIND_VIA: u32 = 0x0F03;
/// `PrimitiveGuids` kind of arcs (entry count = `Arcs6` record count on every corpus board; R20261102T0609).
const GUID_KIND_ARC: u32 = 0x0D01;
/// `PrimitiveGuids` kind of fills (entry count = `Fills6` record count on every corpus board with fills: 22 / 49 / 50;
/// entries sit after the texts' 0x1105 block, R20261109T1214).
const GUID_KIND_FILL: u32 = 0x1206;
/// `PrimitiveGuids` kind of texts (entry count = `Texts6` record count on every corpus board: 636 / 1 / 503 / 1 / 491).
const GUID_KIND_TEXT: u32 = 0x1105;
/// Kinds a new block of fill entries follows when the file has no fill entry yet (the corpus block order).
const GUID_FILL_AFTER: [u32; 3] = [0x1105, 0x1004, 0x0D01];
/// Kinds a first block of region / shape-based region entries follows (corpus order: … 0x1206 fills, 0x1359
/// regions, 0x1459 shape-based regions, 0x155a …).
const GUID_REGION_AFTER: [u32; 4] = [0x1206, 0x1105, 0x1004, 0x0D01];
const GUID_SB_REGION_AFTER: [u32; 5] = [0x1359, 0x1206, 0x1105, 0x1004, 0x0D01];
/// `Regions6` / `ShapeBasedRegions6` entries (corpus: both kinds count exactly the region records of each board).
const GUID_KIND_REGION: u32 = 0x1359;
/// `PrimitiveGuids` kind of polygons (entry count = `Polygons6` record count on every corpus board: 19 / 5 / 7;
/// the block sits after 0x0309, R20261109T1611).
const GUID_KIND_POLYGON: u32 = 0x040A;
/// Kinds a first block of polygon entries follows (corpus order: 0x0053, 0x0054, 0x0116, 0x0208, 0x0309, 0x040A …).
const GUID_POLYGON_AFTER: [u32; 5] = [0x0309, 0x0208, 0x0116, 0x0054, 0x0053];
/// `PrimitiveGuids` kind of dimensions (entry count = `Dimensions6` record count: 22 on the only corpus board with
/// dimensions, its block follows the polygons' 0x040A block).
const GUID_KIND_DIMENSION: u32 = 0x050B;
/// `PrimitiveGuids` kinds of components / pads / 3D bodies (entry counts = `Components6` / `Pads6` /
/// `ComponentBodies6` / `ShapeBasedComponentBodies6` record counts on the corpus: 175 / 579 / 170 / 170 on one board).
const GUID_KIND_COMPONENT: u32 = 0x0309;
const GUID_KIND_PAD: u32 = 0x0E02;
const GUID_KIND_BODY: u32 = 0x155A;
const GUID_KIND_SB_BODY: u32 = 0x165A;
/// Kinds a first block of dimension entries follows (corpus order: … 0x0309, 0x040A, 0x050B …).
const GUID_DIMENSION_AFTER: [u32; 6] = [0x040A, 0x0309, 0x0208, 0x0116, 0x0054, 0x0053];

/// Edited file dimensions: `Dimensions6` record index → (index into `Board::dimensions`, edited record) – QUEUE Q-024.
type DimEdits = std::collections::BTreeMap<usize, (usize, Vec<(String, String)>)>;

/// Records of a `Dimensions6/Data` stream: `u16 tag | u32 len | |K=V|…\0` (corpus tag 1).
fn dimension_frames(data: &[u8]) -> usize {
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
    let d = match (a.lines.first(), b.lines.first(), &a.text, &b.text) {
        (Some(p), Some(q), _, _) => q.start - p.start,
        (None, None, Some(p), Some(q)) => q.position - p.position,
        _ => return None,
    };
    let mut m = a.clone();
    let sh = |p: Point| Point::new(p.x + d.x, p.y + d.y);
    for l in m.lines.iter_mut() {
        l.start = sh(l.start);
        l.end = sh(l.end);
    }
    if let Some(t) = m.text.as_mut() {
        t.position = sh(t.position);
    }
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
    let last = k.chars().last()?;
    if let Some(mid) = k.strip_prefix("TEXT").map(|r| &r[..r.len() - 1]) {
        if mid.chars().all(|c| c.is_ascii_digit()) {
            return axis(last);
        }
    }
    if let Some(r) = k.strip_prefix("REFERENCE") {
        let r = &r[..r.len() - 1];
        if let Some(n) = r.strip_suffix("POINT") {
            if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
                return axis(last);
            }
        }
    }
    None
}

/// Shift every coordinate key of a dimension record by `d` (values written like the file: `1234.5678mil`).
fn shift_dimension_kv(kv: &mut [(String, String)], d: Point) {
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

/// A `Dimensions6/Data` stream without the records at `del` (record indices); every kept record whose
/// `VINDEXFORSAVE` equals its old index gets its new index (RefEDA writes the record index there).
fn drop_dimension_records(
    data: &[u8],
    del: &std::collections::BTreeSet<usize>,
    moves: &std::collections::BTreeMap<usize, Point>,
    edits: &DimEdits,
) -> crate::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len());
    let (mut i, mut k, mut kept) = (0usize, 0usize, 0usize);
    while i + 6 <= data.len() {
        let len = u32::from_le_bytes([data[i + 2], data[i + 3], data[i + 4], data[i + 5]]) as usize;
        let end = i + 6 + len;
        if end > data.len() {
            return Err(err("Dimensions6: truncated record"));
        }
        if let Some((_, rec)) = edits.get(&k).filter(|_| !del.contains(&k)) {
            // an edited record (QUEUE Q-024): written from its key / value pairs, the frame tag kept
            let mut f = new_dimension_record(rec, kept)?;
            f[..2].copy_from_slice(&data[i..i + 2]);
            out.extend_from_slice(&f);
            kept += 1;
        } else if !del.contains(&k) {
            // a moved record: coordinate keys shifted (gap 8e slice 2)
            let shifted = moves
                .get(&k)
                .map(|d| shift_dimension_body(&data[i + 6..end], *d));
            let body: &[u8] = shifted.as_deref().unwrap_or(&data[i + 6..end]);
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
    Ok(out)
}

/// One `Dimensions6` record of a dimension added in the editor: tag 1, length, `|K=V|…` with `VINDEXFORSAVE` = its
/// index in the stream, NUL-terminated (corpus form).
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
    let mut out = vec![1u8, 0u8];
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(&b);
    Ok(out)
}
const GUID_KIND_SB_REGION: u32 = 0x1459;

pub(crate) fn fresh_guid(salt: u64) -> [u8; 16] {
    use std::hash::{BuildHasher, Hasher};
    let mut out = [0u8; 16];
    for (k, chunk) in out.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_usize(k);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    out[7] = (out[7] & 0x0f) | 0x40; // version 4 (random) in the little-endian GUID layout
    out[8] = (out[8] & 0x3f) | 0x80;
    out
}

/// Template record of `kind` to copy for a new object: a free copper record if there is one, else the first.
fn template_record<'a>(recs: &[&'a [u8]], prefer_len: Option<usize>) -> Option<&'a [u8]> {
    let free = |r: &[u8]| {
        r.len() > 14 && r[5 + 5..5 + 7] == [0xff, 0xff] && r[5 + 7..5 + 9] == [0xff, 0xff]
    };
    recs.iter()
        .find(|r| free(r) && prefer_len.is_none_or(|n| r.len() == n))
        .or_else(|| recs.iter().find(|r| free(r)))
        .or_else(|| recs.first())
        .copied()
}

// Q-121: the Polygons6 record patching (Pour Over, shelved, pour settings) lives in its own file (G23 ceiling)
#[path = "pcbwrite_polygons.rs"]
mod polygons;
use polygons::{
    hatch_fill_as_tracks, hatch_keys, patch_polygon_records, pour_over_style, pour_track_head,
    pour_track_leaves, pour_track_ok, write_restore_nets,
};

fn net_index(net: Option<tr_model::NetId>, map: &crate::pcbdoc::SourceMap) -> crate::Result<u16> {
    match net {
        None => Ok(0xffff),
        Some(n) => map
            .nets
            .iter()
            .position(|x| *x == n)
            .map(|i| i as u16)
            .ok_or_else(|| err("new net – the writer saves objects on existing nets only")),
    }
}

/// A new record of a LOCKED object (Properties › Locked on copper that is not in the file yet, Q-095): the head's
/// unlocked bit cleared – `head_into` writes every new record unlocked.
fn lock_into(r: &mut [u8], locked: bool) {
    if locked {
        let fl = u16::from_le_bytes([r[6], r[7]]) & !crate::pcbdoc::PRIM_UNLOCKED;
        r[6..8].copy_from_slice(&fl.to_le_bytes());
    }
}

/// A new record of a keep-out track, arc or fill (one that was deleted, saved and brought back by Undo): the head flag
/// and the kinds it forbids at body byte `at` – `head_into` writes every new record as no keep-out.
fn keepout_into(r: &mut [u8], f: &tr_model::PrimFlags, at: usize) {
    if !f.keepout {
        return;
    }
    r[7] |= 0x02;
    if let Some(b) = r.get_mut(5 + at) {
        *b = f.keepout_restrictions();
    }
}

/// Can a copy of the template record `r` hold the flags `f`? A short record of an old file has no byte for the
/// restrictions; it always means that everything is forbidden.
fn has_room(r: &[u8], f: &tr_model::PrimFlags, at: usize) -> bool {
    !f.keepout || f.keepout_allows == 0 || r.len() > 5 + at
}

fn head_into(r: &mut [u8], layer: u8, net: u16) {
    r[5] = layer;
    // not a keep-out, not locked (a template record may be a locked one – R3 lock bit)
    let fl = (u16::from_le_bytes([r[6], r[7]]) & !0x0200) | crate::pcbdoc::PRIM_UNLOCKED;
    r[6..8].copy_from_slice(&fl.to_le_bytes());
    r[8..10].copy_from_slice(&net.to_le_bytes());
    r[10..12].copy_from_slice(&[0xff, 0xff]); // no polygon
    r[12..14].copy_from_slice(&[0xff, 0xff]); // no component
}

/// A new polygon-fill region record for one shape: head and properties of `tpl` (a fill record of the same file and
/// layer) with polygon index `pi`, net "none" (fill records carry the polygon's net only through the polygon) and
/// `SUBPOLYINDEX` = `sub`; outer ring + holes as plain f64 rings (`Regions6`) or, `shape_based`, the outer ring as
/// (n + 1) 37-byte line vertices and the holes in the plain form (`ShapeBasedRegions6`).
fn new_fill_record(
    sh: &tr_model::Shape,
    tpl: &[u8],
    pi: u16,
    sub: usize,
    shape_based: bool,
) -> crate::Result<Vec<u8>> {
    if tpl.len() < 5 + 22 {
        return Err(err("region template record too short"));
    }
    let body = &tpl[5..];
    let mut head = body[..18].to_vec();
    head[3..5].copy_from_slice(&[0xff, 0xff]); // net
    head[5..7].copy_from_slice(&pi.to_le_bytes()); // polygon
    head[7..9].copy_from_slice(&[0xff, 0xff]); // component
                                               // hole count (u16 at head 14; corpus: equals the record's hole rings on every region) – the template's count
                                               // made RefEDA fail with "Catastrophic failure" loading Regions6 (oracle R20261102T1725)
    let holes =
        u16::try_from(sh.holes.len()).map_err(|_| err("too many holes in one fill shape"))?;
    head[14..16].copy_from_slice(&holes.to_le_bytes());
    let pl = u32_at(body, 18)?;
    let mut props = body
        .get(22..22 + pl)
        .ok_or_else(|| err("region template props"))?
        .to_vec();
    set_or_add_key(&mut props, "SUBPOLYINDEX", &sub.to_string());
    let mut out = vec![tpl[0], 0, 0, 0, 0];
    out.extend_from_slice(&head);
    out.extend_from_slice(&(props.len() as u32).to_le_bytes());
    out.extend_from_slice(&props);
    region_rings(&mut out, sh, shape_based)?;
    refresh_len(&mut out, Framing::Bin);
    Ok(out)
}

/// The rings of a region record: outer clockwise + holes counter-clockwise as plain f64 rings (`Regions6`) or, when
/// `shape_based`, the outer ring as (n + 1) 37-byte line vertices and the holes in the plain form.
/// Why a free region's shape cannot be written in a form RefEDA stores (None = it can). RefEDA 26 measured (Q-143,
/// refeda-session Item 6h): holes are plain point lists in both region streams (no arc vertices), and a region with a
/// hole is never shape-based – its outline is stored flattened (`ISSHAPEBASED=FALSE`; adding a hole to an arc region
/// flattened it). Writing such a shape would change it silently, so it is refused by name.
fn region_save_refusal(sh: &tr_model::Shape) -> Option<&'static str> {
    if sh.holes.iter().any(|h| h.has_arcs()) {
        Some("a region hole with arc edges cannot be saved (RefEDA stores holes as plain point lists – Q-143)")
    } else if sh.outer.has_arcs() && !sh.holes.is_empty() {
        Some("a region with arc edges and holes cannot be saved (RefEDA stores such a region flattened, no arcs – Q-143)")
    } else {
        None
    }
}

fn region_rings(out: &mut Vec<u8>, sh: &tr_model::Shape, shape_based: bool) -> crate::Result<()> {
    let pts = |c: &tr_model::Contour| -> Vec<(i64, i64)> {
        c.vertices
            .iter()
            .map(|v| (to_refeda(v.p.x), to_refeda(v.p.y)))
            .collect()
    };
    let plain = |out: &mut Vec<u8>, ring: &[(i64, i64)]| {
        out.extend_from_slice(&(ring.len() as u32).to_le_bytes());
        for (x, y) in ring {
            out.extend_from_slice(&(*x as f64).to_le_bytes());
            out.extend_from_slice(&(*y as f64).to_le_bytes());
        }
    };
    // ring orientation as in every corpus fill record: outer clockwise, holes counter-clockwise (RefEDA dropped the
    // writer's counter-clockwise outers silently on load – oracle R20261102T1725)
    let area2 = |r: &[(i64, i64)]| -> i128 {
        (0..r.len())
            .map(|i| {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                a.0 as i128 * b.1 as i128 - b.0 as i128 * a.1 as i128
            })
            .sum()
    };
    let oriented = |mut r: Vec<(i64, i64)>, cw: bool| {
        if (area2(&r) > 0) == cw {
            r.reverse();
        }
        r
    };
    let sh_outer = &sh.outer;
    if sh_outer.has_arcs() {
        // Q-109: true arcs – the shape vertices (outer clockwise like every corpus record) in ShapeBasedRegions6,
        // the outline flattened at the records' ARCRESOLUTION (0.5 mil) in Regions6
        let cw = sh_outer.cw();
        if shape_based {
            let n = cw.vertices.len();
            out.extend_from_slice(&(n as u32).to_le_bytes());
            let i32c = |c: tr_model::Coord| -> crate::Result<[u8; 4]> {
                Ok(i32::try_from(to_refeda(c))
                    .map_err(|_| err("coordinate range"))?
                    .to_le_bytes())
            };
            let mut ring: Vec<[u8; 37]> = Vec::with_capacity(n + 1);
            for k in 0..n {
                let v = cw.vertices[k];
                let mut b = [0u8; 37];
                b[1..5].copy_from_slice(&i32c(v.p.x)?);
                b[5..9].copy_from_slice(&i32c(v.p.y)?);
                if let Some(a) = v.arc {
                    let next = cw.vertices[(k + 1) % n].p;
                    let ang = |q: tr_model::Point| {
                        let d = ((q.y - a.center.y) as f64)
                            .atan2((q.x - a.center.x) as f64)
                            .to_degrees();
                        let d = d.rem_euclid(360.0);
                        (d * 1e9).round() / 1e9
                    };
                    let (sa, ea) = if a.ccw {
                        (ang(v.p), ang(next))
                    } else {
                        (ang(next), ang(v.p))
                    };
                    let r = ((v.p.x - a.center.x) as f64).hypot((v.p.y - a.center.y) as f64);
                    b[0] = 1;
                    b[9..13].copy_from_slice(&i32c(a.center.x)?);
                    b[13..17].copy_from_slice(&i32c(a.center.y)?);
                    b[17..21].copy_from_slice(&i32c(r.round() as tr_model::Coord)?);
                    b[21..29].copy_from_slice(&sa.to_le_bytes());
                    b[29..37].copy_from_slice(&ea.to_le_bytes());
                }
                ring.push(b);
            }
            // the first vertex again at the end, as every corpus record
            if let Some(f) = ring.first().copied() {
                ring.push(f);
            }
            for b in &ring {
                out.extend_from_slice(b);
            }
        } else {
            let flat = tr_model::Contour::from_points(cw.flatten(tr_model::units::mil(0.5)));
            plain(out, &oriented(pts(&flat), true));
        }
    } else {
        let outer = oriented(pts(sh_outer), true);
        if shape_based {
            out.extend_from_slice(&(outer.len() as u32).to_le_bytes());
            for (x, y) in outer.iter().chain(outer.first()) {
                let mut v = [0u8; 37];
                v[1..5].copy_from_slice(
                    &(i32::try_from(*x).map_err(|_| err("coordinate range"))?).to_le_bytes(),
                );
                v[5..9].copy_from_slice(
                    &(i32::try_from(*y).map_err(|_| err("coordinate range"))?).to_le_bytes(),
                );
                out.extend_from_slice(&v);
            }
        } else {
            plain(out, &outer);
        }
    }
    for h in &sh.holes {
        plain(out, &oriented(pts(h), false));
    }
    Ok(())
}

/// RefEDA's V7 layer name of a file layer id (`V7_LAYER` of region records: TOP, MID1…30, BOTTOM, …, PLANE1…16,
/// MECHANICAL1…16 – the reader's `layer_by_name` backwards).
fn v7_layer_name(id: u8) -> Option<String> {
    Some(match id {
        1 => "TOP".into(),
        2..=31 => format!("MID{}", id - 1),
        32 => "BOTTOM".into(),
        33 => "TOPOVERLAY".into(),
        34 => "BOTTOMOVERLAY".into(),
        35 => "TOPPASTE".into(),
        36 => "BOTTOMPASTE".into(),
        37 => "TOPSOLDER".into(),
        38 => "BOTTOMSOLDER".into(),
        39..=54 => format!("PLANE{}", id - 38),
        55 => "DRILLGUIDE".into(),
        56 => "KEEPOUT".into(),
        57..=72 => format!("MECHANICAL{}", id - 56),
        73 => "DRILLDRAWING".into(),
        74 => "MULTILAYER".into(),
        _ => return None,
    })
}

/// The vertex series of an outline record (`Polygons6`, the board record): `KIND<i>` / `VX` / `VY` / `CX` / `CY` /
/// `SA` / `EA` / `R` per vertex, the first vertex repeated at the end (every corpus record). A straight edge is
/// `KIND=0` with the arc keys at zero; an arc edge is `KIND=1` on the vertex it LEAVES with the centre, the radius
/// and the two angles in degrees, counter-clockwise from `SA` to `EA` (so the vertex sits at `SA` when the outline
/// runs counter-clockwise through the arc and at `EA` otherwise – what the reader takes the direction from). Points
/// and centres must lie on the file grid (1e-4 mil).
pub(crate) fn outline_series(c: &tr_model::Contour) -> crate::Result<String> {
    let on_grid =
        |v: Point| from_refeda(to_refeda(v.x)) == v.x && from_refeda(to_refeda(v.y)) == v.y;
    let n = c.vertices.len();
    let mut t = String::new();
    for i in 0..=n {
        if n == 0 {
            break;
        }
        let v = c.vertices[i % n];
        if !on_grid(v.p) {
            return Err(err("a polygon vertex is off the file grid (1e-4 mil)"));
        }
        // the repeated closing vertex carries no edge of its own
        match v.arc.filter(|_| i < n) {
            None => t.push_str(&format!(
                "|KIND{i}=0|VX{i}={}|VY{i}={}|CX{i}=0mil|CY{i}=0mil|SA{i}= 0.00000000000000E+0000|\
                 EA{i}= 0.00000000000000E+0000|R{i}=0mil",
                mil_text(v.p.x),
                mil_text(v.p.y)
            )),
            Some(a) => {
                if !on_grid(a.center) {
                    return Err(err(
                        "an arc centre of a polygon outline is off the file grid (1e-4 mil)",
                    ));
                }
                let e = c.vertices[(i + 1) % n].p;
                let ang = |q: Point| {
                    ((q.y - a.center.y) as f64)
                        .atan2((q.x - a.center.x) as f64)
                        .to_degrees()
                        .rem_euclid(360.0)
                };
                let (sa, ea) = if a.ccw {
                    (ang(v.p), ang(e))
                } else {
                    (ang(e), ang(v.p))
                };
                let radius = from_refeda(to_refeda((v.p - a.center).len().round() as Coord));
                t.push_str(&format!(
                    "|KIND{i}=1|VX{i}={}|VY{i}={}|CX{i}={}|CY{i}={}|SA{i}={}|EA{i}={}|R{i}={}",
                    mil_text(v.p.x),
                    mil_text(v.p.y),
                    mil_text(a.center.x),
                    mil_text(a.center.y),
                    rot_text(sa),
                    rot_text(ea),
                    mil_text(radius)
                ));
            }
        }
    }
    Ok(t)
}

/// A new `Polygons6` text record for an added solid copper pour (board Place › Polygon Pour, UX baseline gap 8): the
/// corpus key order (every corpus polygon record: SELECTION … MINPRIMLENGTH, the vertices as KIND/VX/VY/CX/CY/SA/EA/R
/// with the first vertex repeated at the end, SHELVED … OBEYPOLYGONCUTOUT, NET last when the pour has a net);
/// settings from the model (the keys the reader takes back), the rest at the corpus values; NUL-terminated.
fn new_polygon_record(
    p: &tr_model::Polygon,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Vec<u8>> {
    let layer = crate::pcbdoc::layer_id(p.layer, &map.copper)
        .ok_or_else(|| err(format!("layer {:?} cannot be written", p.layer)))?;
    let lname =
        v7_layer_name(layer).ok_or_else(|| err(format!("layer {:?} has no V7 name", p.layer)))?;
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    let s = &p.settings;
    // island threshold: the reader multiplies AREATHRESHOLD by 254² – only values that come back exactly are written
    let (islands, area) = if s.min_island_area > 0.0 {
        let v = s.min_island_area / (254.0 * 254.0);
        let t = format!("{v:.6}");
        if t.parse::<f64>().unwrap_or(0.0) * 254.0 * 254.0 != s.min_island_area {
            return Err(err("this island area threshold cannot be stored exactly"));
        }
        (true, t)
    } else {
        (false, "250000000000.000000".to_string())
    };
    if s.neck_from_rule && s.min_neck <= 0 {
        return Err(err(
            "Remove Necks with Obey Rules needs a neck width above 0 to be saved",
        ));
    }
    // Q-121: HATCHSTYLE, TRACKWIDTH and GRIDSIZE of the fill mode (N-051, measured)
    let hatch = hatch_keys(s);
    let mut t = format!(
        "|SELECTION=FALSE|LAYER={lname}|LOCKED={locked}|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|\
         PRIMITIVELOCK=TRUE|POLYGONTYPE=Polygon|POUROVER={}|REMOVEDEAD={}|GRIDSIZE={grid}|TRACKWIDTH={tw}|\
         HATCHSTYLE={style}|USEOCTAGONS=FALSE|MINPRIMLENGTH=3mil",
        tf(s.pour_over_same_net),
        tf(s.remove_dead_copper),
        locked = tf(p.flags.locked),
        grid = mil_text(hatch.2.unwrap_or(tr_model::units::mil(20.0))),
        tw = mil_text(hatch.1),
        style = hatch.0
    );
    t.push_str(&outline_series(&p.outline)?);
    t.push_str(&format!(
        "|SHELVED={}|RESTORELAYER={}|RESTORENET=|REMOVEISLANDSBYAREA={}|REMOVENECKS={}|AREATHRESHOLD={area}|\
         ARCRESOLUTION={}|NECKWIDTHTHRESHOLD={}{}|POUROVERSTYLE={}|NAME={}|POURINDEX={}|IGNOREVIOLATIONS={}|\
         OPTIMALVOIDROTATION=TRUE|OBEYPOLYGONCUTOUT=TRUE",
        // shelved (N-051, measured): SHELVED=TRUE + RESTORELAYER = the layer it had, LAYER unchanged; RESTORENET is
        // filled by `write_restore_nets`
        tf(p.shelved),
        if p.shelved { lname.as_str() } else { "UNKNOWN" },
        tf(islands),
        tf(s.min_neck > 0),
        mil_text(s.arc_tolerance),
        if s.min_neck > 0 {
            mil_text(s.min_neck)
        } else {
            "5mil".to_string()
        },
        // "Obey Rules": the key only where set, after NECKWIDTHTHRESHOLD (corpus key order, Q-099 spec §2)
        if s.neck_from_rule {
            "|NECKWIDTHFROMRULE=TRUE"
        } else {
            ""
        },
        pour_over_style(s.pour_over()),
        p.name,
        s.priority,
        tf(p.ignore_violations)
    ));
    if p.net.is_some() {
        t.push_str(&format!("|NET={}", net_index(p.net, map)?));
    }
    // AUTONAME: only where set, after NET (corpus key order, Q-043 spec §11a)
    if p.auto_name {
        t.push_str("|AUTONAME=TRUE");
    }
    let mut body = t.into_bytes();
    body.push(0);
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&body);
    Ok(out)
}

/// A new free solid-region record (board Place › Solid Region, UX baseline gap 8) for `Regions6` (plain rings) or
/// `ShapeBasedRegions6` (`shape_based`): head and properties of a free copper region record of the same stream when
/// there is one, else the corpus form (type 11, head flags 0x000C, props `V7_LAYER=…|NAME= |KIND=0|SUBPOLYINDEX=-1|
/// UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil` + NUL – identical in both streams on
/// every corpus board); layer byte + `V7_LAYER`, net, hole count, `KIND` and `SUBPOLYINDEX=-1` set from the region.
/// `KIND` = 0 solid copper, 1 polygon pour cutout, 3 board cutout (QUEUE Q-053; the corpus records of kind 1 and 3
/// have the key set and the head of a free copper region). A board cutout also gets RefEDA's own keys and layer byte
/// (Q-224, measured: byte 56, `V7_LAYER=MULTILAYER|LAYER=KEEPOUT|KEEPOUT=TRUE|ISBOARDCUTOUT=TRUE`; `KIND` 0 or 3).
/// The locked flag is the region's. A keep-out region (pasted, or brought back by Undo after a save) is a copy of a
/// keep-out region's record when the file has one; its head flag and `KEEPOUTRESTRICTIONS` are set from the region.
fn new_free_region_record(
    rg: &tr_model::Region,
    recs: &[&[u8]],
    map: &crate::pcbdoc::SourceMap,
    shape_based: bool,
) -> crate::Result<Vec<u8>> {
    let free_copper = |r: &&&[u8]| {
        r.len() >= 5 + 22 && {
            let b = &r[5..];
            let pl = u32::from_le_bytes([b[18], b[19], b[20], b[21]]) as usize;
            b[5..9] == [0xff; 4]
                && b.get(22..22 + pl).is_some_and(|p| {
                    let p = String::from_utf8_lossy(p);
                    p.split('|').any(|kv| kv == "KIND=0")
                        && !p.contains("PADINDEX")
                        && !p.contains("KEEPOUTRESTRICTIONS")
                        && !p.contains("ISBOARDCUTOUT=TRUE")
                })
        }
    };
    let layer = crate::pcbdoc::layer_id(rg.layer, &map.copper)
        .ok_or_else(|| err(format!("layer {:?} cannot be written", rg.layer)))?;
    let lname =
        v7_layer_name(layer).ok_or_else(|| err(format!("layer {:?} has no V7 name", rg.layer)))?;
    let free_keepout = |r: &&&[u8]| {
        r.len() >= 5 + 22 && {
            let b = &r[5..];
            let pl = u32::from_le_bytes([b[18], b[19], b[20], b[21]]) as usize;
            b[2] & 0x02 != 0
                && b[5..9] == [0xff; 4]
                && b.get(22..22 + pl).is_some_and(|p| {
                    let p = String::from_utf8_lossy(p);
                    p.split('|').any(|kv| kv == "KIND=0")
                        && !p.contains("PADINDEX")
                        && !p.contains("ISBOARDCUTOUT=TRUE")
                })
        }
    };
    let solid_keepout = rg.flags.keepout && rg.kind == tr_model::RegionKind::Copper;
    let own = recs.iter().find(|r| solid_keepout && free_keepout(r));
    let (ty, mut head, mut props) = match own.or_else(|| recs.iter().find(free_copper)) {
        Some(t) => {
            let b = &t[5..];
            let pl = u32_at(b, 18)?;
            (t[0], b[..18].to_vec(), b[22..22 + pl].to_vec())
        }
        None => {
            let mut h = vec![0u8; 18];
            h[1] = 0x0c;
            h[9..13].copy_from_slice(&[0xff; 4]);
            (
                11u8,
                h,
                format!(
                    "V7_LAYER={lname}|NAME= |KIND=0|SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil|\
                     ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0"
                )
                .into_bytes(),
            )
        }
    };
    let cutout = rg.kind == tr_model::RegionKind::BoardCutout;
    let mut r5 = vec![0u8; 5];
    r5.extend_from_slice(&head);
    head_into(
        &mut r5,
        if cutout { 56 } else { layer },
        net_index(rg.net, map)?,
    );
    if rg.flags.locked {
        let fl = u16::from_le_bytes([r5[6], r5[7]]) & !crate::pcbdoc::PRIM_UNLOCKED;
        r5[6..8].copy_from_slice(&fl.to_le_bytes());
    }
    if rg.flags.keepout {
        r5[7] |= 0x02;
    }
    head.copy_from_slice(&r5[5..23]);
    let holes =
        u16::try_from(rg.shape.holes.len()).map_err(|_| err("too many holes in one region"))?;
    head[14..16].copy_from_slice(&holes.to_le_bytes());
    // V7_LAYER is the FIRST key of a region's props (no leading '|' – set_key looks for "|KEY=")
    match props.strip_prefix(b"V7_LAYER=".as_slice()) {
        Some(rest) => {
            let end = rest
                .iter()
                .position(|&c| c == b'|' || c == 0)
                .unwrap_or(rest.len());
            let mut np = format!("V7_LAYER={lname}").into_bytes();
            np.extend_from_slice(&rest[end..]);
            props = np;
        }
        None => set_or_add_key(&mut props, "V7_LAYER", &lname),
    }
    let kind = match rg.kind {
        tr_model::RegionKind::Copper => "0",
        tr_model::RegionKind::PolygonCutout => "1",
        tr_model::RegionKind::BoardCutout => "3",
        // Q-143 (RefEDA 26 measured, refeda-session Item 6h): Cavity = KIND=4 with its depth in CAVITYHEIGHT
        tr_model::RegionKind::Cavity => "4",
    };
    if cutout {
        set_or_add_key(&mut props, "LAYER", "KEEPOUT");
        set_or_add_key(&mut props, "KEEPOUT", "TRUE");
        set_or_add_key(&mut props, "ISBOARDCUTOUT", "TRUE");
    }
    if solid_keepout {
        // absent in a record copied from plain copper: left out
        let _ = set_key(&mut props, "LAYER", |_| lname.clone());
    }
    if solid_keepout || (rg.flags.keepout && rg.flags.keepout_allows != 0) {
        let mask = rg.flags.keepout_restrictions().to_string();
        set_or_add_key(&mut props, "KEEPOUTRESTRICTIONS", &mask);
    }
    set_or_add_key(&mut props, "KIND", kind);
    if rg.kind == tr_model::RegionKind::Cavity {
        set_or_add_key(&mut props, "CAVITYHEIGHT", &mil_text(rg.cavity_height));
    }
    set_or_add_key(&mut props, "SUBPOLYINDEX", "-1");
    // Q-109: true arcs live in the shape-based copy only when the record says so (props equal in both streams);
    // an arc outline with holes never gets here (`region_save_refusal`, Q-143)
    set_or_add_key(
        &mut props,
        "ISSHAPEBASED",
        if rg.shape.outer.has_arcs() {
            "TRUE"
        } else {
            "FALSE"
        },
    );
    let mut out = vec![ty, 0, 0, 0, 0];
    out.extend_from_slice(&head);
    out.extend_from_slice(&(props.len() as u32).to_le_bytes());
    out.extend_from_slice(&props);
    region_rings(&mut out, &rg.shape, shape_based)?;
    refresh_len(&mut out, Framing::Bin);
    Ok(out)
}

/// A `Pads6` record with block 0 (the designator: u8 length + characters) replaced.
fn with_pad_name(r: &[u8], name: &str) -> crate::Result<Vec<u8>> {
    let n0 = u32_at(r, 1)?;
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
    if b.len() > 255 {
        return Err(err("pad designator too long"));
    }
    let mut out = vec![r[0]];
    out.extend(((b.len() + 1) as u32).to_le_bytes());
    out.push(b.len() as u8);
    out.extend(b);
    out.extend(
        r.get(1 + 4 + n0..)
            .ok_or_else(|| err("pad record truncated"))?,
    );
    Ok(out)
}

/// A new `Pads6` record (writer v5 – QUEUE Q-071 adds the last two sources), in this order of preference:
/// 1. a copy of a FREE pad record of the same file whose pad equals `p` apart from position and designator, with the
///    name (block 0) and the position (geometry block 13 / 17) replaced;
/// 2. a copy of ANY pad record of the file (free or a component's) with the same stack, hole, rotation and masks –
///    head net / polygon / component replaced as for new tracks (free, unlocked) – Place › Pad adopting a net;
/// 3. a fresh record for a pad with a simple Round / Rect / Octagon shape and a round hole (or an SMD pad) in the
///    layout this crate's synthetic sample board uses (6 blocks, 103-byte geometry, no per-layer block). Self-consistent
///    with the reader; that the reference tool opens it is UNVERIFIED (no oracle lane – same status as the fresh
///    track record of an empty board).
fn new_pad_record(
    p: &tr_model::Pad,
    recs: &[&[u8]],
    orig: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Vec<u8>> {
    let same = |q: &tr_model::Pad| {
        let mut a = q.clone();
        a.id = p.id;
        a.position = p.position;
        a.name = p.name.clone();
        &a == p
    };
    let similar = |q: &tr_model::Pad| {
        q.stack == p.stack
            && q.hole == p.hole
            && q.rotation == p.rotation
            && q.solder_mask == p.solder_mask
            && q.paste_mask == p.paste_mask
            && q.clearance == p.clearance
            && q.connect == p.connect
            && !q.flags.keepout
    };
    let rec_of = |q: &tr_model::Pad| map.recs.get(&tr_model::ObjectId::from(q.id).0).map(|r| r.1);
    let exact = orig
        .pads()
        .iter()
        .filter(|q| q.component.is_none() && same(q))
        .find_map(rec_of);
    let (tpl_ix, patch_head) = match exact {
        Some(ix) => (Some(ix), false),
        None => (
            orig.pads().iter().filter(|q| similar(q)).find_map(rec_of),
            true,
        ),
    };
    let fresh;
    let tpl: &[u8] = match tpl_ix {
        Some(ix) => recs
            .get(ix)
            .copied()
            .ok_or_else(|| err("pad template record missing"))?,
        None => {
            fresh = fresh_pad_record(p, map)?;
            &fresh
        }
    };
    // blocks: type u8, then 6 × (u32 len | block)
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(6);
    let mut i = 1usize;
    for _ in 0..6 {
        let n = u32_at(tpl, i)?;
        blocks.push(
            tpl.get(i + 4..i + 4 + n)
                .ok_or_else(|| err("pad template truncated"))?
                .to_vec(),
        );
        i += 4 + n;
    }
    let name: Vec<u8> = p
        .name
        .chars()
        .map(|c| {
            if (c as u32) < 256 {
                c as u32 as u8
            } else {
                b'?'
            }
        })
        .collect();
    if name.len() > 255 {
        return Err(err("pad designator too long"));
    }
    let mut b0 = vec![name.len() as u8];
    b0.extend(name);
    blocks[0] = b0;
    if patch_head && tpl_ix.is_some() {
        let g = &mut blocks[4];
        if g.len() < 14 {
            return Err(err("pad template geometry too short"));
        }
        let layer = g[0];
        // head_into works on a binary record (type + length first); the pad head starts the geometry block
        let mut tmp = vec![0u8; 5];
        tmp.extend_from_slice(&g[..14]);
        head_into(&mut tmp, layer, net_index(p.net, map)?);
        g[..14].copy_from_slice(&tmp[5..]);
    }
    set_i32(&mut blocks[4], 13, to_refeda(p.position.x))?;
    set_i32(&mut blocks[4], 17, to_refeda(p.position.y))?;
    let mut out = vec![tpl[0]];
    for b in blocks {
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(b);
    }
    Ok(out)
}

/// Fresh `Pads6` record for [`new_pad_record`] case 3 (designator and position are set by the caller).
fn fresh_pad_record(p: &tr_model::Pad, map: &crate::pcbdoc::SourceMap) -> crate::Result<Vec<u8>> {
    fresh_pad_record_on(p, &map.copper, || net_index(p.net, map))
}

/// [`fresh_pad_record`] without the PcbDoc `SourceMap` (Q-301: also the form of a new library footprint's
/// through-hole / bottom-side pad): `copper` maps file copper ids to stack indices, `net` gives the file net index
/// (0xffff = none), asked only once the pad itself is writable. Designator and position are set by the caller.
pub(crate) fn fresh_pad_record_on(
    p: &tr_model::Pad,
    copper: &std::collections::HashMap<u8, u8>,
    net: impl FnOnce() -> crate::Result<u16>,
) -> crate::Result<Vec<u8>> {
    use tr_model::{PadShape, PadShapeKind, PadStack};
    let simple = |s: &PadShape| -> crate::Result<(u8, i64, i64)> {
        match s {
            PadShape::Simple {
                kind,
                size_x,
                size_y,
                offset,
            } if *offset == Point::ORIGIN => Ok((
                match kind {
                    PadShapeKind::Round => 1,
                    PadShapeKind::Rect => 2,
                    PadShapeKind::Octagon => 3,
                    _ => {
                        return Err(err(
                            "a new pad of this shape needs a pad of the same shape in the file",
                        ))
                    }
                },
                to_refeda(*size_x),
                to_refeda(*size_y),
            )),
            _ => Err(err(
                "a new pad of this shape needs a pad of the same shape in the file",
            )),
        }
    };
    let (layer, top, mid, bot, hole, plated) = match (&p.stack, &p.hole) {
        (
            PadStack::Through {
                top,
                mid,
                bottom,
                per_layer,
                ..
            },
            Some(h),
        ) if per_layer.is_empty()
            && h.kind == tr_model::HoleKind::Round
            && h.offset == Point::ORIGIN =>
        {
            (
                74u8,
                simple(top)?,
                simple(mid)?,
                simple(bottom)?,
                to_refeda(h.diameter),
                h.plated,
            )
        }
        (PadStack::Smd { layer, shape }, None) => {
            let id = crate::pcbdoc::layer_id(*layer, copper)
                .ok_or_else(|| err("pad layer cannot be written"))?;
            let s = simple(shape)?;
            (id, s, s, s, 0, false)
        }
        _ => {
            return Err(err(
                "a new pad of this kind needs a pad of the same kind in the file",
            ))
        }
    };
    if p.rotation != 0.0
        || p.clearance.is_some()
        || p.connect.is_some()
        || p.solder_mask != tr_model::Expansion::FromRules
    {
        return Err(err(
            "a new pad with overrides needs a pad of the same kind in the file",
        ));
    }
    let paste_none = match p.paste_mask {
        tr_model::Expansion::None => true,
        tr_model::Expansion::FromRules => false,
        _ => {
            return Err(err(
                "a new pad with a manual paste expansion needs such a pad in the file",
            ))
        }
    };
    let mut g = vec![layer];
    g.extend((0x000cu16).to_le_bytes()); // unlocked
    g.extend(net()?.to_le_bytes());
    g.extend([0xff; 4]); // no polygon, no component
    g.extend([0xff; 4]);
    for v in [0, 0, top.1, top.2, mid.1, mid.2, bot.1, bot.2, hole] {
        g.extend((v as i32).to_le_bytes());
    }
    g.extend([top.0, mid.0, bot.0]);
    g.extend(0.0f64.to_le_bytes());
    g.extend([u8::from(plated), 0, 0]); // plated, ?, simple stack
    g.extend([0u8; 40]);
    // geometry @86 = paste-mask expansion (no opening for a through-hole pad), @90 = solder-mask expansion
    if paste_none {
        g[86..90].copy_from_slice(&(crate::pcbdoc::PAD_NO_OPENING).to_le_bytes());
    }
    let mut out = vec![2u8];
    for blk in [vec![0u8], vec![0], b"|&|0".to_vec(), vec![0], g, Vec::new()] {
        out.extend((blk.len() as u32).to_le_bytes());
        out.extend(blk);
    }
    Ok(out)
}

/// A new `Tracks6` record: a copy of a free copper track of the same file with layer, net, ends and width replaced.
fn new_track_record(
    t: &tr_model::Track,
    recs: &[&[u8]],
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Vec<u8>> {
    // no track in the file (e.g. a blank board from Add New, QUEUE Q-012): a 49-byte free-track record (type 4, flags
    // 0x000C = unlocked, no net / polygon / component, V7 layer code at body 41 set below) – RefEDA-opens UNVERIFIED
    let fresh: Vec<u8> = {
        let mut r = vec![4u8, 49, 0, 0, 0];
        let mut body = vec![0u8; 49];
        body[1] = 0x0c;
        body[3..13].copy_from_slice(&[0xff; 10]);
        body[44] = 0x01; // V7 code 0x01xxxxxx (set below from the layer)
        r.extend(body);
        r
    };
    let tpl = template_record(recs, None)
        .filter(|r| has_room(r, &t.flags, crate::pcbdoc::TRACK_KEEPOUT_MASK))
        .unwrap_or(&fresh);
    let mut r = tpl.to_vec();
    if r.len() < 5 + 33 {
        return Err(err("track template record too short"));
    }
    let layer = crate::pcbdoc::layer_id(t.layer, &map.copper)
        .ok_or_else(|| err(format!("layer {:?} cannot be written", t.layer)))?;
    set_v7_new(&mut r, 5 + 41, layer); // RefEDA takes the layer from this code, not from the byte
    head_into(&mut r, layer, net_index(t.net, map)?);
    lock_into(&mut r, t.flags.locked);
    keepout_into(&mut r, &t.flags, crate::pcbdoc::TRACK_KEEPOUT_MASK);
    set_i32(&mut r, 5 + 13, to_refeda(t.start.x))?;
    set_i32(&mut r, 5 + 17, to_refeda(t.start.y))?;
    set_i32(&mut r, 5 + 21, to_refeda(t.end.x))?;
    set_i32(&mut r, 5 + 25, to_refeda(t.end.y))?;
    set_i32(&mut r, 5 + 29, to_refeda(t.width))?;
    // a new record is never a SmartUnion member (the template may be one)
    if r.len() >= 5 + crate::smartunion::TRACK_UNION_OFFSET + 4 {
        set_i32(&mut r, 5 + crate::smartunion::TRACK_UNION_OFFSET, 0)?;
    }
    Ok(r)
}

/// A new `Arcs6` record: a copy of an arc record of the same file (a free copper arc when present) with layer, net,
/// centre, radius, start / end angle and width replaced.
fn new_arc_record(
    a: &tr_model::Arc,
    recs: &[&[u8]],
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Vec<u8>> {
    // no arc in the file (e.g. a new board): the common 60-byte free-arc record of the corpus (type 1, flags 0x000C = unlocked,
    // bytes 9..13 = ff, tail 45..60 as on the corpus' free arcs with byte 48 = 0) – RefEDA-opens UNVERIFIED
    let fresh: Vec<u8> = {
        let mut r = vec![1u8, 60, 0, 0, 0];
        let mut body = vec![0u8; 60];
        body[1] = 0x0c;
        body[9..13].copy_from_slice(&[0xff; 4]);
        body[52] = 0x0b;
        body[54] = 0x02;
        body[55] = 0x01;
        r.extend(body);
        r
    };
    let tpl = template_record(recs, None)
        .filter(|r| has_room(r, &a.flags, crate::pcbdoc::ARC_KEEPOUT_MASK))
        .unwrap_or(&fresh);
    let mut r = tpl.to_vec();
    if r.len() < 5 + 33 {
        return Err(err("arc template record too short"));
    }
    let layer = crate::pcbdoc::layer_id(a.layer, &map.copper)
        .ok_or_else(|| err(format!("layer {:?} cannot be written", a.layer)))?;
    set_v7_new(&mut r, 5 + 52, layer); // RefEDA takes the layer from this code, not from the byte
    head_into(&mut r, layer, net_index(a.net, map)?);
    lock_into(&mut r, a.flags.locked);
    keepout_into(&mut r, &a.flags, crate::pcbdoc::ARC_KEEPOUT_MASK);
    set_i32(&mut r, 5 + 13, to_refeda(a.center.x))?;
    set_i32(&mut r, 5 + 17, to_refeda(a.center.y))?;
    set_i32(&mut r, 5 + 21, to_refeda(a.radius))?;
    set_f64(&mut r, 5 + 25, a.start_angle)?;
    set_f64(&mut r, 5 + 33, a.end_angle)?;
    set_i32(&mut r, 5 + 41, to_refeda(a.width))?;
    if r.len() >= 5 + crate::smartunion::ARC_UNION_OFFSET + 4 {
        set_i32(&mut r, 5 + crate::smartunion::ARC_UNION_OFFSET, 0)?;
    }
    Ok(r)
}

/// A new `Fills6` record (board Place › Fill, UX baseline gap 8): a copy of a free fill of the same file – else the
/// corpus' 50-byte free-fill form (type 6, flags 0x000C = unlocked, bytes 9..13 = ff, V7 layer code at body 42) – with
/// layer, net, both corners and the rotation replaced.
fn new_fill_rect_record(
    f: &tr_model::Fill,
    recs: &[&[u8]],
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Vec<u8>> {
    let fresh: Vec<u8> = {
        let mut r = vec![6u8, 50, 0, 0, 0];
        let mut body = vec![0u8; 50];
        body[1] = 0x0c;
        body[9..13].copy_from_slice(&[0xff; 4]);
        body[45] = 0x01; // V7 code 0x01xxxxxx (set below from the layer)
        r.extend(body);
        r
    };
    let tpl = template_record(recs, Some(5 + 50))
        .filter(|r| has_room(r, &f.flags, crate::pcbdoc::FILL_KEEPOUT_MASK))
        .unwrap_or(&fresh);
    let mut r = tpl.to_vec();
    if r.len() < 5 + 46 {
        return Err(err("fill template record too short"));
    }
    let layer = crate::pcbdoc::layer_id(f.layer, &map.copper)
        .ok_or_else(|| err(format!("layer {:?} cannot be written", f.layer)))?;
    if let Some(c) = v7_code(layer) {
        r[5 + 42..5 + 46].copy_from_slice(&c.to_le_bytes()); // RefEDA takes the layer from this code
    }
    head_into(&mut r, layer, net_index(f.net, map)?);
    lock_into(&mut r, f.flags.locked);
    keepout_into(&mut r, &f.flags, crate::pcbdoc::FILL_KEEPOUT_MASK);
    set_i32(&mut r, 5 + 13, to_refeda(f.corner1.x))?;
    set_i32(&mut r, 5 + 17, to_refeda(f.corner1.y))?;
    set_i32(&mut r, 5 + 21, to_refeda(f.corner2.x))?;
    set_i32(&mut r, 5 + 25, to_refeda(f.corner2.y))?;
    set_f64(&mut r, 5 + 29, f.rotation)?;
    Ok(r)
}

/// A new `Texts6` record (board Place › String, UX baseline gap 8): a copy of a free text of the same file (else any
/// text) with head (layer, no net / polygon / component), position, height, rotation 0 / the model's, not mirrored, stroke
/// width, no designator / comment flags (bytes 40 / 41), the font (byte 43: stroke 0 / TrueType 1 with bold, italic and
/// name – Q-131), not inverted (byte 110), the
/// `WideStrings6` index (byte 115) and the V7 layer code (226) replaced; the string block holds the 8-bit text.
fn new_text_record(
    t: &tr_model::Text,
    recs: &[&[u8]],
    map: &crate::pcbdoc::SourceMap,
    wide_ix: Option<u32>,
) -> crate::Result<Vec<u8>> {
    // no text in the file (e.g. a blank board from Add New, QUEUE Q-029): the blank stroke text record (the
    // writer takes only free stroke-font strings as added texts)
    let blank = blank_text_record();
    let tpl = template_record(recs, None).unwrap_or(blank.as_slice());
    let g_len = u32_at(tpl, 1)?;
    if g_len < 230 {
        return Err(err("text template record too short"));
    }
    let mut r = tpl.to_vec();
    let layer = crate::pcbdoc::layer_id(t.layer, &map.copper)
        .ok_or_else(|| err(format!("layer {:?} cannot be written", t.layer)))?;
    head_into(&mut r, layer, 0xffff);
    set_i32(&mut r, 5 + 13, to_refeda(t.position.x))?;
    set_i32(&mut r, 5 + 17, to_refeda(t.position.y))?;
    set_i32(&mut r, 5 + 21, to_refeda(t.height))?;
    set_f64(&mut r, 5 + 27, t.rotation)?;
    r[5 + 35] = u8::from(t.mirrored);
    set_i32(&mut r, 5 + 36, to_refeda(t.stroke_width))?;
    r[5 + 40] = 0;
    r[5 + 41] = 0;
    // QUEUE Q-131: the font (format notes pcb_texts6.md, as `pcbdoc::text_style` reads it): byte 43 = 1 TrueType with
    // bold (44) / italic (45) and the name in 46..110 (UTF-16LE, NUL padded, 32 units); 0 = stroke font (the name
    // field keeps the template's). RefEDA opening a written TrueType string is UNVERIFIED (no oracle lane).
    match &t.font {
        tr_model::Font::TrueType { name, bold, italic } => {
            r[5 + 43] = 1;
            r[5 + 44] = u8::from(*bold);
            r[5 + 45] = u8::from(*italic);
            let mut units: Vec<u16> = name.encode_utf16().take(31).collect();
            units.resize(32, 0);
            for (k, u) in units.iter().enumerate() {
                r[5 + 46 + 2 * k..5 + 48 + 2 * k].copy_from_slice(&u.to_le_bytes());
            }
        }
        _ => r[5 + 43] = 0,
    }
    r[5 + 110] = 0;
    if let Some(w) = wide_ix {
        r[5 + 115..5 + 119].copy_from_slice(&w.to_le_bytes());
    }
    if let Some(c) = v7_code(layer) {
        r[5 + 226..5 + 230].copy_from_slice(&c.to_le_bytes());
    }
    with_text_string(&r, &t.text)
}

/// A new `Vias6` record: a copy of a free via of the same file (the common 321-byte form when present) with
/// position, diameter (also every per-layer diameter equal to the template's), hole, span and net replaced.
fn new_via_record(
    v: &tr_model::Via,
    recs: &[&[u8]],
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Vec<u8>> {
    // no via in the file (e.g. a blank board from Add New, QUEUE Q-029): the common 321-byte free-via record
    let fresh = fresh_via_record();
    let tpl = template_record(recs, Some(5 + 321)).unwrap_or(&fresh);
    let fresh_used = std::ptr::eq(tpl, fresh.as_slice());
    let mut r = tpl.to_vec();
    if r.len() < 5 + 31 {
        return Err(err("via template record too short"));
    }
    let id = |i: u8| crate::pcbdoc::layer_id(tr_model::Layer::Copper(i), &map.copper);
    let (from, to) = (
        id(v.from).ok_or_else(|| err("via start layer cannot be written"))?,
        id(v.to).ok_or_else(|| err("via end layer cannot be written"))?,
    );
    let old_d = get_i32(&r, 5 + 21)?;
    head_into(&mut r, 74, net_index(v.net, map)?);
    lock_into(&mut r, v.flags.locked);
    set_i32(&mut r, 5 + 13, to_refeda(v.position.x))?;
    set_i32(&mut r, 5 + 17, to_refeda(v.position.y))?;
    set_i32(&mut r, 5 + 21, to_refeda(v.diameter))?;
    set_i32(&mut r, 5 + 25, to_refeda(v.hole))?;
    r[5 + 29] = from;
    r[5 + 30] = to;
    // per-layer diameter table: 32 consecutive i32 equal to the template diameter
    let mut o = 5 + 31;
    while o + 128 <= r.len() {
        if (0..32).all(|k| get_i32(&r, o + 4 * k).ok() == Some(old_d)) {
            for k in 0..32 {
                set_i32(&mut r, o + 4 * k, to_refeda(v.diameter))?;
            }
            break;
        }
        o += 1;
    }
    if fresh_used {
        // the 4 bytes after the table hold the diameter as well on every corpus via (one diameter only there)
        set_i32(&mut r, 5 + FRESH_VIA_TABLE_END, to_refeda(v.diameter))?;
    }
    Ok(r)
}

/// End (in the record body) of the per-layer diameter table of [`fresh_via_record`] (32 × i32 from body byte 71).
const FRESH_VIA_TABLE_END: usize = 71 + 128;

/// A `Vias6` record to start a new via from when the file has none to copy (QUEUE Q-029): every corpus free via is
/// 321 bytes long and they differ only in head flags, net, position, two expansion bytes (body 70 / 72, 0 on most)
/// and a 32-byte block at body 259..291 that is the same within a file (purpose UNVERIFIED – left zero here).
/// Body: layer 74 (multi-layer), flags 0x006c, no net / polygon / component, the corpus' default sizes (23.6 mil
/// diameter, 11.8 mil hole, span 1 → 32 – all replaced by the writer) and the corpus' remaining constant bytes.
/// RefEDA-opens UNVERIFIED (no oracle lane).
pub(crate) fn fresh_via_record() -> Vec<u8> {
    let mut g = vec![0u8; 321];
    let put = |g: &mut [u8], at: usize, b: &[u8]| g[at..at + b.len()].copy_from_slice(b);
    put(&mut g, 0, &[74, 0x6c, 0x00]);
    put(&mut g, 3, &[0xff; 10]);
    let dia = 0x0003_9abc_i32.to_le_bytes();
    let hole = 0x0001_cd5e_i32.to_le_bytes();
    put(&mut g, 21, &dia);
    put(&mut g, 25, &hole);
    put(&mut g, 29, &[1, 32]);
    put(&mut g, 32, &hole);
    put(&mut g, 36, &[4]);
    put(&mut g, 38, &0x0001_8079_i32.to_le_bytes());
    put(&mut g, 42, &[0xf2, 0, 3, 0, 0xf2, 0, 3, 0]);
    put(&mut g, 54, &(-170_684_i32).to_le_bytes());
    put(&mut g, 61, &[1, 1, 1, 1, 0, 1, 1]);
    for k in 0..33 {
        put(&mut g, 71 + 4 * k, &dia);
    }
    put(&mut g, 203, &[0x0f, 0, 3, 1]);
    put(&mut g, 242, &(-170_684_i32).to_le_bytes());
    put(&mut g, 254, &[0x2a]);
    put(
        &mut g,
        291,
        &[0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 0x7f],
    );
    put(&mut g, 304, &[0x1e]);
    put(&mut g, 308, &[0x09]);
    put(&mut g, 320, &[1]);
    let mut r = vec![3u8];
    r.extend(321u32.to_le_bytes());
    r.extend(g);
    r
}

/// Keep the side streams consistent after added / dropped track and via records: `Tracks6/Header` / `Vias6/Header`
/// (record count), `PrimitiveGuids` (kind, index, GUID per primitive: dropped entries removed, later indices shifted,
/// new entries with fresh GUIDs after the last entry of their kind) and `UniqueIDPrimitiveInformation`
/// (`PRIMITIVEINDEX` / `PRIMITIVEOBJECTID` text records – only pads in the corpus; Track / Via entries renumbered).
/// Is `key` one of the indexed vertex keys of an outline record (`KIND12`, `VX0`, `SA3` …)?
fn is_vertex_key(key: &str) -> bool {
    ["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"]
        .iter()
        .any(|p| {
            key.strip_prefix(p)
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// The |K=V| text `body` with its vertex series (`is_vertex_key`) replaced by `series` (from [`outline_series`]) at
/// the place of the first vertex key; every other key keeps its bytes and its place. Errors when the text has no
/// vertex key.
fn with_outline_series(body: &[u8], series: &str) -> crate::Result<Vec<u8>> {
    let end = body.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let (text, tail) = body.split_at(end);
    let mut out = Vec::with_capacity(body.len() + series.len());
    let mut put = false;
    for part in text.split(|&b| b == b'|') {
        if part.is_empty() {
            continue;
        }
        let key = part.split(|&b| b == b'=').next().unwrap_or(&[]);
        if is_vertex_key(&String::from_utf8_lossy(key)) {
            if !put {
                out.extend_from_slice(series.as_bytes());
                put = true;
            }
            continue;
        }
        out.push(b'|');
        out.extend_from_slice(part);
    }
    if !put {
        return Err(err("the outline record has no vertex series"));
    }
    out.extend_from_slice(tail);
    Ok(out)
}

/// Drop `|key=value` from a |K=V| text (nothing happens when the key is missing).
fn remove_key(text: &mut Vec<u8>, key: &str) {
    let pat = format!("|{key}=");
    if let Some(pos) = text.windows(pat.len()).position(|w| w == pat.as_bytes()) {
        let ve = text[pos + 1..]
            .iter()
            .position(|&b| b == b'|' || b == 0)
            .map_or(text.len(), |n| pos + 1 + n);
        text.drain(pos..ve);
    }
}

/// Deleted polygon pours (UX baseline gap 8d): their `Polygons6` records are dropped (header = new count) and the head
/// polygon index (body bytes 5..7) of every record of the binary primitive streams that points at a later polygon
/// is lowered by the number of deleted polygons before it (0xFFFF = no polygon stays). The fill records of the deleted
/// polygons themselves were dropped before (region streams) or refused (other streams).
fn drop_polygons(
    streams: &mut [(String, Vec<u8>)],
    del: &std::collections::BTreeSet<usize>,
    stats: &mut PcbWriteStats,
) {
    for (name, data) in streams.iter_mut() {
        let key = name.trim_start_matches('/').to_string();
        match key.as_str() {
            "Polygons6/Data" => {
                let fr = frames(data, Framing::Text);
                let mut out = Vec::with_capacity(data.len());
                for (ix, (a, b)) in fr.iter().enumerate() {
                    if !del.contains(&ix) {
                        out.extend_from_slice(&data[*a..*b]);
                    }
                }
                *data = out;
                stats.streams.push(key);
            }
            "Tracks6/Data"
            | "Arcs6/Data"
            | "Fills6/Data"
            | "Vias6/Data"
            | "Regions6/Data"
            | "ShapeBasedRegions6/Data" => {
                let mut changed = false;
                for (a, b) in frames(data, Framing::Bin) {
                    if b - a < 12 {
                        continue;
                    }
                    let pi = u16::from_le_bytes([data[a + 10], data[a + 11]]);
                    if pi == 0xffff {
                        continue;
                    }
                    let n = del.range(..pi as usize).count() as u16;
                    if n > 0 {
                        data[a + 10..a + 12].copy_from_slice(&(pi - n).to_le_bytes());
                        changed = true;
                    }
                }
                if changed {
                    stats.streams.push(key);
                }
            }
            _ => {}
        }
    }
    let n = streams
        .iter()
        .find(|(n, _)| n.trim_start_matches('/') == "Polygons6/Data")
        .map(|(_, d)| frames(d, Framing::Text).len() as u32);
    if let (Some(n), Some((_, d))) = (
        n,
        streams
            .iter_mut()
            .find(|(n, _)| n.trim_start_matches('/') == "Polygons6/Header"),
    ) {
        if d.len() >= 4 {
            d[0..4].copy_from_slice(&n.to_le_bytes());
        } else {
            *d = n.to_le_bytes().to_vec();
        }
    }
}

fn renumber_side_streams(
    streams: &mut [(String, Vec<u8>)],
    st: &Structure,
    stats: &mut PcbWriteStats,
) -> crate::Result<()> {
    let count = |streams: &[(String, Vec<u8>)], key: &str, f: Framing| -> Option<u32> {
        streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == key)
            .map(|(_, d)| frames(d, f).len() as u32)
    };
    let nt = count(streams, "Tracks6/Data", Framing::Bin);
    let nv = count(streams, "Vias6/Data", Framing::Bin);
    let na = count(streams, "Arcs6/Data", Framing::Bin);
    let nf = count(streams, "Fills6/Data", Framing::Bin);
    let nx = count(streams, "Texts6/Data", Framing::Blocks(2));
    let nr = count(streams, "Regions6/Data", Framing::Bin);
    let np = count(streams, "Pads6/Data", Framing::Blocks(6));
    let nsr = count(streams, "ShapeBasedRegions6/Data", Framing::Bin);
    let npoly = count(streams, "Polygons6/Data", Framing::Text);
    let ncomp = count(streams, "Components6/Data", Framing::Text);
    let nbody = count(streams, "ComponentBodies6/Data", Framing::Bin);
    let nsbody = count(streams, "ShapeBasedComponentBodies6/Data", Framing::Bin);
    let ndim = streams
        .iter()
        .find(|(n, _)| n.trim_start_matches('/') == "Dimensions6/Data")
        .map(|(_, d)| dimension_frames(d) as u32);
    let shift = |set: &std::collections::BTreeSet<usize>, ix: usize| -> Option<usize> {
        if set.contains(&ix) {
            None
        } else {
            Some(ix - set.range(..ix).count())
        }
    };
    // regions: new fill records are inserted before their template record (`region_ins`), dropped ones removed
    let region_ix = |ix: usize| -> Option<usize> {
        shift(&st.del_regions, ix)
            .map(|n| n + st.region_ins.range(..=ix).map(|(_, c)| c).sum::<usize>())
    };
    let region_added: Vec<usize> = st
        .region_ins
        .iter()
        .flat_map(|(t, c)| {
            let first = t - st.del_regions.range(..*t).count()
                + st.region_ins.range(..*t).map(|(_, c)| c).sum::<usize>();
            first..first + c
        })
        .collect();
    for (name, data) in streams.iter_mut() {
        let key = name.trim_start_matches('/').to_string();
        match key.as_str() {
            "Tracks6/Header"
            | "Vias6/Header"
            | "Arcs6/Header"
            | "Fills6/Header"
            | "Texts6/Header"
            | "Regions6/Header"
            | "ShapeBasedRegions6/Header"
            | "Components6/Header"
            | "ComponentBodies6/Header"
            | "ShapeBasedComponentBodies6/Header"
            | "Pads6/Header" => {
                let n = match key.as_str() {
                    "Tracks6/Header" => nt,
                    "Vias6/Header" => nv,
                    "Arcs6/Header" => na,
                    "Fills6/Header" => nf,
                    "Texts6/Header" => nx,
                    "Regions6/Header" => nr,
                    "Pads6/Header" => np,
                    "Components6/Header" => ncomp,
                    "ComponentBodies6/Header" => nbody,
                    "ShapeBasedComponentBodies6/Header" => nsbody,
                    _ => nsr,
                };
                if let (Some(n), true) = (n, data.len() >= 4) {
                    data[0..4].copy_from_slice(&n.to_le_bytes());
                    stats.streams.push(key);
                }
            }
            "PrimitiveGuids/Data" => {
                let mut ents: Vec<(u32, u32, [u8; 16])> = data
                    .as_chunks::<24>()
                    .0
                    .iter()
                    .map(|c| {
                        let mut g = [0u8; 16];
                        g.copy_from_slice(&c[8..24]);
                        (
                            u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                            u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
                            g,
                        )
                    })
                    .collect();
                let mut kept = Vec::with_capacity(ents.len() + 8);
                for (k, ix, g) in ents.drain(..) {
                    let set = match k {
                        GUID_KIND_TRACK => &st.del_tracks,
                        GUID_KIND_VIA => &st.del_vias,
                        GUID_KIND_ARC => &st.del_arcs,
                        GUID_KIND_FILL => &st.del_fills,
                        GUID_KIND_TEXT => &st.del_texts,
                        GUID_KIND_REGION | GUID_KIND_SB_REGION => &st.del_regions,
                        GUID_KIND_DIMENSION => &st.del_dims,
                        GUID_KIND_POLYGON => &st.del_polys,
                        _ => {
                            kept.push((k, ix, g));
                            continue;
                        }
                    };
                    let nix = if matches!(k, GUID_KIND_REGION | GUID_KIND_SB_REGION) {
                        region_ix(ix as usize)
                    } else {
                        shift(set, ix as usize)
                    };
                    if let Some(nix) = nix {
                        kept.push((k, nix as u32, g));
                    }
                }
                for (kind, n_now, added) in [
                    (GUID_KIND_TRACK, nt, st.add_tracks.len()),
                    (GUID_KIND_VIA, nv, st.add_vias.len()),
                    (GUID_KIND_ARC, na, st.add_arcs.len()),
                    (GUID_KIND_FILL, nf, st.add_fills.len()),
                    (GUID_KIND_TEXT, nx, st.add_texts.len()),
                    (GUID_KIND_REGION, nr, st.add_regions),
                    (GUID_KIND_SB_REGION, nsr, st.add_regions),
                    (GUID_KIND_POLYGON, npoly, st.add_polys.len()),
                    (GUID_KIND_DIMENSION, ndim, st.add_dims.len()),
                    (GUID_KIND_COMPONENT, ncomp, 0),
                    (GUID_KIND_PAD, np, st.add_pads.len()),
                    (GUID_KIND_BODY, nbody, 0),
                    (GUID_KIND_SB_BODY, nsbody, 0),
                ] {
                    let Some(n_now) = n_now else { continue };
                    // component copies (gap 7b): their records come last in each stream
                    let added = added
                        + if matches!(kind, GUID_KIND_REGION | GUID_KIND_SB_REGION) {
                            0 // counted in `add_regions` / `region_ins`
                        } else {
                            st.clone_guids.get(&kind).copied().unwrap_or(0)
                        };
                    if matches!(
                        kind,
                        GUID_KIND_COMPONENT | GUID_KIND_PAD | GUID_KIND_BODY | GUID_KIND_SB_BODY
                    ) && !kept.iter().any(|e| e.0 == kind)
                    {
                        // a kind the file keeps no entries of (e.g. a library footprint without pad GUIDs): none added
                        continue;
                    }
                    if added == 0 {
                        continue;
                    }
                    let first_new = n_now as usize - added;
                    let ixs: Vec<usize> = if matches!(kind, GUID_KIND_REGION | GUID_KIND_SB_REGION)
                    {
                        region_added.clone()
                    } else {
                        (first_new..first_new + added).collect()
                    };
                    // after the last entry of this kind; a first fill block follows the texts' block (corpus order)
                    let after = |k: u32| kept.iter().rposition(|e| e.0 == k).map(|p| p + 1);
                    let at = after(kind)
                        .or_else(|| {
                            let order: &[u32] = match kind {
                                GUID_KIND_FILL => &GUID_FILL_AFTER,
                                GUID_KIND_REGION => &GUID_REGION_AFTER,
                                GUID_KIND_SB_REGION => &GUID_SB_REGION_AFTER,
                                GUID_KIND_POLYGON => &GUID_POLYGON_AFTER,
                                GUID_KIND_DIMENSION => &GUID_DIMENSION_AFTER,
                                _ => &[],
                            };
                            order.iter().find_map(|k| after(*k))
                        })
                        .unwrap_or(kept.len());
                    let new: Vec<_> = ixs
                        .iter()
                        .map(|&i| (kind, i as u32, fresh_guid(((kind as u64) << 32) | i as u64)))
                        .collect();
                    kept.splice(at..at, new);
                    if matches!(kind, GUID_KIND_REGION | GUID_KIND_SB_REGION) {
                        // entries of this kind in record order (in-place inserts change the order)
                        let pos: Vec<usize> =
                            (0..kept.len()).filter(|&i| kept[i].0 == kind).collect();
                        let mut ents: Vec<_> = pos.iter().map(|&i| kept[i]).collect();
                        ents.sort_by_key(|e| e.1);
                        for (p, e) in pos.into_iter().zip(ents) {
                            kept[p] = e;
                        }
                    }
                }
                let mut out = Vec::with_capacity(kept.len() * 24);
                for (k, ix, g) in &kept {
                    out.extend_from_slice(&k.to_le_bytes());
                    out.extend_from_slice(&ix.to_le_bytes());
                    out.extend_from_slice(g);
                }
                *data = out;
                stats.streams.push(key);
            }
            "UniqueIDPrimitiveInformation/Data" => {
                let fr = frames(data, Framing::Text);
                let mut out = Vec::with_capacity(data.len());
                let mut changed = false;
                for (s, e) in fr {
                    let rec = &data[s..e];
                    let text = String::from_utf8_lossy(&rec[4..]).to_string();
                    let kind = text
                        .split('|')
                        .find_map(|kv| kv.strip_prefix("PRIMITIVEOBJECTID="))
                        .unwrap_or("");
                    let set = match kind {
                        "Track" => Some(&st.del_tracks),
                        "Via" => Some(&st.del_vias),
                        "Arc" => Some(&st.del_arcs),
                        "Fill" => Some(&st.del_fills),
                        "Text" => Some(&st.del_texts),
                        "Region" => Some(&st.del_regions),
                        "Dimension" => Some(&st.del_dims),
                        "Polygon" => Some(&st.del_polys),
                        _ => None,
                    };
                    let Some(set) = set else {
                        out.extend_from_slice(rec);
                        continue;
                    };
                    let ix: usize = text
                        .split('|')
                        .find_map(|kv| kv.strip_prefix("PRIMITIVEINDEX="))
                        .and_then(|v| v.trim_end_matches('\0').parse().ok())
                        .unwrap_or(usize::MAX);
                    changed = true;
                    let nix = if kind == "Region" {
                        (ix != usize::MAX).then(|| region_ix(ix)).flatten()
                    } else {
                        (ix != usize::MAX).then(|| shift(set, ix)).flatten()
                    };
                    if let Some(nix) = nix {
                        let mut r = rec.to_vec();
                        let mut body = r[4..].to_vec();
                        set_key(&mut body, "PRIMITIVEINDEX", |_| nix.to_string())?;
                        r.truncate(4);
                        r.extend_from_slice(&body);
                        refresh_len(&mut r, Framing::Text);
                        out.extend_from_slice(&r);
                    }
                }
                if changed {
                    *data = out;
                    stats.streams.push(key);
                }
            }
            _ => {}
        }
    }
    // the UniqueID header counts its records
    let nu = count(streams, "UniqueIDPrimitiveInformation/Data", Framing::Text);
    if let Some((_, d)) = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "UniqueIDPrimitiveInformation/Header")
    {
        if let (Some(n), true) = (nu, d.len() >= 4) {
            d[0..4].copy_from_slice(&n.to_le_bytes());
        }
    }
    let ng = streams
        .iter()
        .find(|(n, _)| n.trim_start_matches('/') == "PrimitiveGuids/Data")
        .map(|(_, d)| (d.len() / 24) as u32);
    if let Some((_, d)) = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "PrimitiveGuids/Header")
    {
        if let (Some(n), true) = (ng, d.len() >= 4) {
            d[0..4].copy_from_slice(&n.to_le_bytes());
        }
    }
    Ok(())
}

/// A component copy to write (UX baseline gap 7b): see [`AddComp`].
struct CloneSet {
    id: tr_model::ComponentId,
    /// New `Components6` index (file components first, copies in order).
    index: usize,
    /// Where the records come from.
    tpl: Tpl,
    /// Placed from a footprint (see [`AddComp::own_texts`]): the component record says what the model says.
    placed: bool,
    xf: Xf,
    /// (stream, template record index, the copy's part) – template parts in board order paired with the copy's. A
    /// record of a library footprint ([`Tpl::Donor`]) has index [`DONOR_BASE`] + its position in [`Donors::recs`].
    parts: Vec<(Rec, usize, tr_model::ObjectId)>,
    /// copy text id → the template text's string
    tpl_texts: HashMap<u64, String>,
    /// The component's own designator / comment strings that are not copies of template texts: written as new
    /// stroke text records.
    own_texts: Vec<tr_model::TextId>,
    /// New `UNIQUEID` of the copy (8 capital letters, unique in the file).
    uid: String,
}

/// Where the records of an added component come from (QUEUE Q-044).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tpl {
    /// A component of the same file (its index in `Components6`): Edit › Paste of a component, or a second part
    /// of a footprint the board holds already.
    File(usize),
    /// A library footprint kept with the component (`Board::footprint_records`): index into [`Donors::list`].
    Donor(usize),
}

/// First template record index that means "a record of a library footprint" (see [`CloneSet::parts`]).
const DONOR_BASE: usize = 1 << 40;

/// A library footprint an added component was placed from: its primitives as the reader sees them (everything
/// free, footprint origin = board origin) and the records they were read from.
struct Donor {
    /// Template component: at the origin, top side, rotation 0.
    comp: tr_model::Component,
    /// The footprint's primitives in board order – what [`crate::pcblib::LibFootprint::placed`] hands out (the 3D
    /// bodies a board cannot take over are left out there and here).
    parts: tr_model::ComponentParts,
    /// (stream, index into [`Donors::recs`] of that stream) per part, by object id.
    recs: HashMap<u64, (Rec, usize)>,
}

/// The library footprints of the added components of one save.
#[derive(Default)]
struct Donors {
    list: Vec<Donor>,
    of: HashMap<tr_model::ComponentId, usize>,
    /// Records per stream, all donors one after the other (`Rec::Regions` / `Rec::Bodies`: the plain form).
    recs: HashMap<Rec, Vec<Vec<u8>>>,
    /// The `ShapeBasedComponentBodies6` form of an older-form body with arcs, by index into `recs[Bodies]` (Q-321).
    sb_bodies: HashMap<usize, Vec<u8>>,
    /// The embedded models the donors' 3D bodies name (QUEUE Q-096 phase 5), each (id, default rotation, dz) once.
    models: Vec<DonorModel>,
}

/// An embedded model of a library footprint: what the reader makes of its `Models/Data` record, the record itself
/// (text without the length prefix) and its data stream.
struct DonorModel {
    /// The donors ([`Donors::list`]) whose bodies name it.
    of: Vec<usize>,
    model: tr_model::EmbeddedModel,
    record: Vec<u8>,
    data: Vec<u8>,
}

/// Two model records mean the same model in the same default orientation (corpus: records that share an id have
/// the same name, checksum and data and differ in the rotation / dz – one record per (id, orientation)).
fn same_model(a: &tr_model::EmbeddedModel, b: &tr_model::EmbeddedModel) -> bool {
    a.id == b.id && a.rotation == b.rotation && a.dz == b.dz
}

impl Donors {
    /// Read the library footprints of the components `edited` has beyond the file's (`n_file` components).
    fn load(edited: &Board, n_file: usize) -> crate::Result<Donors> {
        let mut out = Donors::default();
        let mut seen: Vec<(std::sync::Arc<tr_model::FootprintRecords>, usize)> = Vec::new();
        for c in edited.components().iter().skip(n_file) {
            let Some(r) = edited.footprint_records(c.id) else {
                continue;
            };
            if let Some((_, k)) = seen.iter().find(|(x, _)| std::sync::Arc::ptr_eq(x, r)) {
                out.of.insert(c.id, *k);
                continue;
            }
            if r.format != "refeda-pcbdoc" {
                continue;
            }
            let (board, _, map) = read_pcbdoc_mapped(&r.name, &r.data)?;
            let unplaceable = crate::pcblib::unplaceable_bodies(&r.data, &board, &map)?;
            let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(r.data.as_slice()))
                .map_err(|e| err(format!("footprint {}: {e}", r.name)))?;
            let mut recs: HashMap<u64, (Rec, usize)> = HashMap::new();
            for (key, rec, framing) in [
                ("/Pads6/Data", Rec::Pads, Framing::Blocks(6)),
                ("/Tracks6/Data", Rec::Tracks, Framing::Bin),
                ("/Arcs6/Data", Rec::Arcs, Framing::Bin),
                ("/Fills6/Data", Rec::Fills, Framing::Bin),
                ("/Regions6/Data", Rec::Regions, Framing::Bin),
                ("/Texts6/Data", Rec::Texts, Framing::Blocks(2)),
                ("/Vias6/Data", Rec::Vias, Framing::Bin),
                ("/ComponentBodies6/Data", Rec::Bodies, Framing::Bin),
            ] {
                let mut data = Vec::new();
                if let Ok(mut s) = comp.open_stream(key) {
                    s.read_to_end(&mut data)?;
                }
                let store = out.recs.entry(rec).or_default();
                let base = store.len();
                for (a, b) in frames(&data, framing) {
                    let r = &data[a..b];
                    // a body the library keeps in the older record form goes to the board in the board form (Q-154)
                    if rec == Rec::Bodies && crate::pcblib::old_form_body(r) {
                        let (b, twin) = old_form_to_board(r)?;
                        if let Some(t) = twin {
                            out.sb_bodies.insert(store.len(), t);
                        }
                        store.push(b);
                    } else {
                        store.push(r.to_vec());
                    }
                }
                for (id, (r0, ix)) in &map.recs {
                    if *r0 == rec {
                        recs.insert(*id, (rec, base + ix));
                    }
                }
            }
            macro_rules! all {
                ($s:ident) => {
                    board.$s().iter().cloned().collect()
                };
            }
            let parts = tr_model::ComponentParts {
                pads: all!(pads),
                tracks: all!(tracks),
                arcs: all!(arcs),
                fills: all!(fills),
                regions: all!(regions),
                texts: all!(texts),
                bodies: board
                    .bodies()
                    .iter()
                    .filter(|x| !unplaceable.contains(&x.id))
                    .cloned()
                    .collect(),
                vias: all!(vias),
                copper: board.copper_count(),
            };
            // the embedded models of the footprint (its in-memory PcbDoc keeps them as a board does)
            let mut mdata = Vec::new();
            if let Ok(mut s) = comp.open_stream("/Models/Data") {
                s.read_to_end(&mut mdata)?;
            }
            let mrecs = frames(&mdata, Framing::Text);
            for (k, m) in board.embedded_models().iter().enumerate() {
                let (Some(ix), Some(&(a, b))) = (m.stream, mrecs.get(k)) else {
                    continue;
                };
                let di = out.list.len();
                if let Some(x) = out.models.iter_mut().find(|x| same_model(&x.model, m)) {
                    x.of.push(di);
                    continue;
                }
                let mut data = Vec::new();
                comp.open_stream(format!("/Models/{ix}"))?
                    .read_to_end(&mut data)?;
                out.models.push(DonorModel {
                    of: vec![di],
                    model: m.clone(),
                    record: mdata[a + 4..b].to_vec(),
                    data,
                });
            }
            let mut tc = c.clone();
            tc.position = Point::ORIGIN;
            tc.rotation = 0.0;
            tc.side = tr_model::Side::Top;
            seen.push((r.clone(), out.list.len()));
            out.of.insert(c.id, out.list.len());
            out.list.push(Donor {
                comp: tc,
                parts,
                recs,
            });
        }
        Ok(out)
    }
}

/// The `ShapeBasedRegions6` form of a plain `Regions6` record (a library footprint stores the plain form only;
/// the same for `ComponentBodies6` → `ShapeBasedComponentBodies6`, corpus: 60118 of 60118 body records have the
/// twin's outline as `u32 n | (n + 1) × 37 bytes` where the plain record has `u32 n | n × 16 bytes`):
/// the same head and properties, the outer ring as `u32 n | (n + 1) × 37-byte line vertices` (the first vertex
/// again at the end), the holes as they are.
fn shape_based_from_plain(r: &[u8]) -> crate::Result<Vec<u8>> {
    let plen = u32_at(r, 5 + 18)?;
    let ring = 5 + 18 + 4 + plen;
    let n = u32_at(r, ring)?;
    let end = ring + 4 + n * 16;
    if r.len() < end {
        return Err(err("region record of a library footprint is too short"));
    }
    let mut out = r[..ring + 4].to_vec();
    let vertex = |k: usize| -> crate::Result<[u8; 37]> {
        let o = ring + 4 + k * 16;
        let mut v = [0u8; 37];
        v[1..5].copy_from_slice(&(get_f64(r, o)?.round() as i32).to_le_bytes());
        v[5..9].copy_from_slice(&(get_f64(r, o + 8)?.round() as i32).to_le_bytes());
        Ok(v)
    };
    for k in (0..n).chain((n > 0).then_some(0)) {
        out.extend_from_slice(&vertex(k)?);
    }
    out.extend_from_slice(&r[end..]);
    refresh_len(&mut out, Framing::Bin);
    Ok(out)
}

/// A `Texts6` record to start a new stroke text from when the file has none to copy: the 252-byte geometry block of
/// the reference files with every field zero (stroke font, not inverted, no barcode) and an empty string.
fn blank_text_record() -> Vec<u8> {
    let mut r = vec![5u8];
    r.extend(252u32.to_le_bytes());
    let mut g = vec![0u8; 252];
    g[1..3].copy_from_slice(&0x000cu16.to_le_bytes());
    g[3..13].copy_from_slice(&[0xff; 10]);
    r.extend(g);
    r.extend(1u32.to_le_bytes());
    r.push(0);
    r
}

/// The designator / comment string `t` of added component number `index` as a new stroke `Texts6` record (see
/// [`new_text_record`]; `tpl` = a text record of the file to start from, else the blank record).
fn own_text_record(
    t: &tr_model::Text,
    tpl: Option<&[u8]>,
    index: usize,
    map: &crate::pcbdoc::SourceMap,
    wide_ix: Option<u32>,
) -> crate::Result<Vec<u8>> {
    let blank = blank_text_record();
    let base: &[u8] = tpl.unwrap_or(&blank);
    let mut r = new_text_record(t, &[base], map, wide_ix)?;
    r[12..14].copy_from_slice(&(index as u16).to_le_bytes());
    r[5 + 40] = u8::from(t.role == tr_model::TextRole::Comment);
    r[5 + 41] = u8::from(t.role == tr_model::TextRole::Designator);
    Ok(r)
}

/// RefEDA's number of a component type (see `ComponentKind::from_code`).
fn kind_code(k: tr_model::ComponentKind) -> u8 {
    use tr_model::ComponentKind as K;
    match k {
        K::Standard => 0,
        K::Mechanical => 1,
        K::Graphical => 2,
        K::NetTie => 3,
        K::NetTieNoBom => 4,
        K::StandardNoBom => 5,
        K::Jumper => 6,
    }
}

/// The keys of a `Components6` record that say what the model says about added component `comp` (both a copy of a
/// file record and a new record get them): footprint, height, lock, component type, the schematic source and the
/// show designator / comment switches. `SOURCEDESCRIPTION` exists only while the component has a description (the
/// reader makes the `Description` parameter from the key's presence).
fn component_model_keys(t: &mut Vec<u8>, comp: &tr_model::Component, uid: &str, e: &Board) {
    let src = comp
        .parameters
        .get("SourceDesignator")
        .cloned()
        .unwrap_or_else(|| comp.designator.clone());
    let link = comp.source.clone().unwrap_or_default();
    let shown = |role: tr_model::TextRole| {
        !e.texts()
            .iter()
            .any(|x| x.component == Some(comp.id) && x.role == role && x.hidden)
    };
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    set_or_add_key(t, "PATTERN", &comp.footprint);
    set_or_add_key(t, "HEIGHT", &mil_text(comp.height));
    set_or_add_key(t, "LOCKED", tf(comp.locked));
    set_or_add_key(t, "NAMEON", tf(shown(tr_model::TextRole::Designator)));
    set_or_add_key(t, "COMMENTON", tf(shown(tr_model::TextRole::Comment)));
    set_or_add_key(t, "SOURCEDESIGNATOR", &src);
    set_or_add_key(t, "SOURCEUNIQUEID", &link.unique_id);
    set_or_add_key(t, "SOURCEHIERARCHICALPATH", &link.hierarchical_path);
    set_or_add_key(t, "SOURCEFOOTPRINTLIBRARY", &comp.library);
    set_or_add_key(t, "SOURCECOMPONENTLIBRARY", &link.component_library);
    set_or_add_key(
        t,
        "SOURCELIBREFERENCE",
        comp.parameters
            .get("LibReference")
            .map_or("", |s| s.as_str()),
    );
    match comp.parameters.get("Description") {
        Some(d) => set_or_add_key(t, "SOURCEDESCRIPTION", d),
        None => remove_key_any_case(t, "SOURCEDESCRIPTION"),
    }
    let code = kind_code(comp.kind);
    set_or_add_key(
        t,
        "COMPONENTKIND",
        &(if code <= 4 { code } else { 0 }).to_string(),
    );
    set_or_add_key(t, "COMPONENTKINDVERSION2", &code.to_string());
    remove_key_any_case(t, "COMPONENTKINDVERSION3");
    set_or_add_key(t, "UNIQUEID", uid);
}

/// Drop `|KEY=value` from a `|K=V|…` record text, whatever the case of the key.
fn remove_key_any_case(text: &mut Vec<u8>, key: &str) {
    let pat = format!("|{key}=");
    let Some(at) = text
        .windows(pat.len())
        .position(|w| w.eq_ignore_ascii_case(pat.as_bytes()))
    else {
        return;
    };
    let end = text[at + 1..]
        .iter()
        .position(|b| *b == b'|' || *b == 0)
        .map_or(text.len(), |p| at + 1 + p);
    text.drain(at..end);
}

/// `Components6` record of a component placed from a library footprint (no record of the file to copy): the key
/// names of the reference files' component records with the model's values; no vault / item link, not in a union.
/// What the reference tool makes of a record written this way is UNVERIFIED (no oracle lane).
fn new_component_record(c: &CloneSet, e: &Board) -> crate::Result<Vec<u8>> {
    let comp = e
        .component(c.id)
        .ok_or_else(|| err("added component missing"))?;
    for v in [&comp.designator, &comp.footprint, &comp.library] {
        if v.contains('|') || v.contains('\0') {
            return Err(err("a component's names may not contain '|'"));
        }
    }
    let layer = match comp.side {
        tr_model::Side::Top => "TOP",
        tr_model::Side::Bottom => "BOTTOM",
    };
    let mut t: Vec<u8> = format!(
        "|SELECTION=FALSE|LAYER={layer}|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|PRIMITIVELOCK=TRUE|X={}|Y={}|PATTERN=|NAMEON=TRUE|COMMENTON=FALSE|GROUPNUM=0|COUNT=0|ROTATION={}|HEIGHT=0mil|NAMEAUTOPOSITION=0|COMMENTAUTOPOSITION=0|SOURCEDESIGNATOR=|SOURCEUNIQUEID=|SOURCEHIERARCHICALPATH=|SOURCEFOOTPRINTLIBRARY=|SOURCECOMPONENTLIBRARY=|SOURCELIBREFERENCE=|FOOTPRINTDESCRIPTION=|CHANNELOFFSET=0|JUMPERSVISIBLE=TRUE|COMPONENTKIND=0|COMPONENTKINDVERSION2=0|UNIQUEID=",
        mil_text(comp.position.x),
        mil_text(comp.position.y),
        rot_text(comp.rotation),
    )
    .chars()
    .map(|ch| u8::try_from(ch as u32).unwrap_or(b'?'))
    .collect();
    t.push(0);
    component_model_keys(&mut t, comp, &c.uid, e);
    let mut r = (t.len() as u32).to_le_bytes().to_vec();
    r.extend_from_slice(&t);
    Ok(r)
}

/// 8 capital letters (RefEDA `UNIQUEID` form) not in `taken`.
pub(crate) fn fresh_uid(salt: u64, taken: &mut std::collections::HashSet<String>) -> String {
    let mut k = 0u64;
    loop {
        let g = fresh_guid(salt.wrapping_mul(31).wrapping_add(k));
        let s: String = g[..8].iter().map(|b| (b'A' + b % 26) as char).collect();
        if taken.insert(s.clone()) {
            return s;
        }
        k += 1;
    }
}

/// Every `UNIQUEID=` value of the text streams (components, pad unique ids, parameter groups).
fn file_uids(streams: &[(String, Vec<u8>)]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for (n, d) in streams {
        let key = n.trim_start_matches('/');
        if !matches!(
            key,
            "Components6/Data" | "UniqueIDPrimitiveInformation/Data" | "PrimitiveParameters/Data"
        ) {
            continue;
        }
        let t = String::from_utf8_lossy(d);
        for kv in t.split('|') {
            if let Some(v) = kv
                .strip_prefix("UNIQUEID=")
                .or_else(|| kv.strip_prefix("PRIMITIVEID="))
            {
                out.insert(v.trim_end_matches('\0').to_string());
            }
        }
    }
    out
}

/// What the records of the component copies need of the file beyond their own streams (QUEUE Q-096 phase 5):
/// * the streams of 3D bodies and vias when the file has none (41 of 549 corpus boards have no
///   `ComponentBodies6` / `ShapeBasedComponentBodies6` / `Models` storage, 27 no `Vias6`): made empty here –
///   `Data` without a record and `Header` = `u32 0`, the form of an empty stream of the other boards;
/// * the embedded models the bodies of the placed library footprints name: a model the file does not hold with
///   that id AND default rotation / dz gets ONE new `Models/Data` record (the library's record as it is – the same
///   keys in libraries and boards, 257 / 17448 records) and its data as stream `Models/<record index>`; the
///   `Models/Header` count follows. Returns whether a model was added.
fn clone_streams(
    streams: &mut Vec<(String, Vec<u8>)>,
    clones: &[CloneSet],
    donors: &Donors,
    orig: &Board,
) -> crate::Result<bool> {
    let has = |streams: &[(String, Vec<u8>)], key: &str| {
        streams
            .iter()
            .any(|(n, _)| n.trim_start_matches('/') == key)
    };
    let ensure = |streams: &mut Vec<(String, Vec<u8>)>, storage: &str| {
        for (leaf, data) in [
            ("Data", Vec::new()),
            ("Header", 0u32.to_le_bytes().to_vec()),
        ] {
            let key = format!("{storage}/{leaf}");
            if !has(streams, &key) {
                streams.push((format!("/{key}"), data));
            }
        }
    };
    let uses = |rec: Rec| clones.iter().any(|c| c.parts.iter().any(|q| q.0 == rec));
    // every kind a placed footprint brings (Q-148: a file without an arc or a fill section took the arcs / fills
    // of a library footprint nowhere and the self-check refused the save)
    for (rec, storages) in [
        (Rec::Pads, &["Pads6"][..]),
        (Rec::Tracks, &["Tracks6"]),
        (Rec::Arcs, &["Arcs6"]),
        (Rec::Fills, &["Fills6"]),
        (Rec::Regions, &["Regions6", "ShapeBasedRegions6"]),
        (Rec::Texts, &["Texts6"]),
        (Rec::Vias, &["Vias6"]),
        (
            Rec::Bodies,
            &["ComponentBodies6", "ShapeBasedComponentBodies6"],
        ),
    ] {
        if uses(rec) {
            for s in storages {
                ensure(streams, s);
            }
        }
    }
    let used: Vec<usize> = clones
        .iter()
        .filter_map(|c| match c.tpl {
            Tpl::Donor(di) => Some(di),
            Tpl::File(_) => None,
        })
        .collect();
    let new: Vec<&DonorModel> = donors
        .models
        .iter()
        .filter(|m| m.of.iter().any(|di| used.contains(di)))
        .filter(|m| {
            !orig
                .embedded_models()
                .iter()
                .any(|x| same_model(x, &m.model))
        })
        .collect();
    if new.is_empty() {
        return Ok(false);
    }
    ensure(streams, "Models");
    let pos = |streams: &[(String, Vec<u8>)], key: &str| {
        streams
            .iter()
            .position(|(n, _)| n.trim_start_matches('/') == key)
            .ok_or_else(|| err(format!("stream {key} missing")))
    };
    let di = pos(streams, "Models/Data")?;
    let mut n = frames(&streams[di].1, Framing::Text).len();
    for m in new {
        let key = format!("Models/{n}");
        if has(streams, &key) {
            return Err(err(format!(
                "the board file has a model stream {key} without its record – the 3D model of a placed footprint is not saved"
            )));
        }
        streams[di]
            .1
            .extend_from_slice(&(m.record.len() as u32).to_le_bytes());
        streams[di].1.extend_from_slice(&m.record);
        streams.push((format!("/{key}"), m.data.clone()));
        n += 1;
    }
    let hi = pos(streams, "Models/Header")?;
    if streams[hi].1.len() < 4 {
        streams[hi].1.resize(4, 0);
    }
    streams[hi].1[0..4].copy_from_slice(&(n as u32).to_le_bytes());
    Ok(true)
}

/// Where the record of a template part is: object id → (stream, record index).
type RecOf<'a> = Box<dyn Fn(u64) -> Option<(Rec, usize)> + 'a>;

fn clone_sets(
    orig: &Board,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
    st: &Structure,
    streams: &[(String, Vec<u8>)],
    donors: &Donors,
) -> crate::Result<Vec<CloneSet>> {
    let mut out = Vec::new();
    if st.add_comps.is_empty() {
        return Ok(out);
    }
    let n_oc = orig.components().len();
    let mut taken = file_uids(streams);
    for (k, a) in st.add_comps.iter().enumerate() {
        // the template's parts and where each one's record is
        let (tp, rec_of): (tr_model::ComponentParts, RecOf) = match a.tpl {
            Tpl::File(ti) => {
                let tid = orig
                    .components()
                    .iter()
                    .nth(ti)
                    .ok_or_else(|| err("template component missing"))?
                    .id;
                (
                    orig.component_parts(tid),
                    Box::new(|id| map.recs.get(&id).copied()),
                )
            }
            Tpl::Donor(di) => {
                let d = &donors.list[di];
                (
                    d.parts.clone(),
                    Box::new(move |id| d.recs.get(&id).map(|(r, ix)| (*r, DONOR_BASE + ix))),
                )
            }
        };
        let (tp, cp, own) = match &a.own_texts {
            None => (tp, edited.component_parts(a.id), Vec::new()),
            Some(own) => (
                split_own_texts(&tp).0,
                split_own_texts(&edited.component_parts(a.id)).0,
                own.clone(),
            ),
        };
        let mut parts = Vec::new();
        let mut tpl_texts = HashMap::new();
        macro_rules! pair {
            ($f:ident) => {
                for (x, y) in tp.$f.iter().zip(&cp.$f) {
                    let (rec, ix) = rec_of(tr_model::ObjectId::from(x.id).0).ok_or_else(|| {
                        err("a part of the copied component has no source record")
                    })?;
                    parts.push((rec, ix, tr_model::ObjectId::from(y.id)));
                }
            };
        }
        pair!(pads);
        pair!(tracks);
        pair!(arcs);
        pair!(fills);
        pair!(regions);
        pair!(texts);
        pair!(bodies);
        pair!(vias);
        for (x, y) in tp.texts.iter().zip(&cp.texts) {
            tpl_texts.insert(y.id.0, x.text.clone());
        }
        // a new text record is a stroke text (`new_text_record`)
        for tid in &own {
            let t = edited
                .texts()
                .get(*tid)
                .ok_or_else(|| err("a string of the added component is missing"))?;
            if t.font != tr_model::Font::Stroke || t.inverted.is_some() || t.barcode.is_some() {
                return Err(err(format!(
                    "the string {:?} of an added component is not a plain stroke text – not saved yet",
                    t.text
                )));
            }
        }
        let own_texts = own;
        out.push(CloneSet {
            id: a.id,
            index: n_oc + k,
            tpl: a.tpl,
            placed: a.own_texts.is_some(),
            xf: a.xf,
            parts,
            tpl_texts,
            own_texts,
            uid: fresh_uid(a.id.0, &mut taken),
        });
    }
    Ok(out)
}

/// Net of a copied part (pads, tracks, arcs, fills, regions); `None` for kinds without a net.
fn part_net(e: &Board, rec: Rec, id: tr_model::ObjectId) -> Option<Option<tr_model::NetId>> {
    match rec {
        Rec::Pads => e.pad(tr_model::PadId(id.0)).map(|x| x.net),
        Rec::Tracks => e.track(tr_model::TrackId(id.0)).map(|x| x.net),
        Rec::Arcs => e.arcs().get(tr_model::ArcId(id.0)).map(|x| x.net),
        Rec::Fills => e.fills().get(tr_model::FillId(id.0)).map(|x| x.net),
        Rec::Regions => e.regions().get(tr_model::RegionId(id.0)).map(|x| x.net),
        Rec::Vias => e.vias().get(tr_model::ViaId(id.0)).map(|x| x.net),
        _ => None,
    }
}

/// `Components6` record of a copy: the template's record moved, with the new `UNIQUEID`, the schematic link cut
/// (`SOURCEUNIQUEID` empty – the copy is not the schematic part of its template), `SOURCEDESIGNATOR` = the copy's
/// designator (or its kept `SourceDesignator`), not in a union.
fn clone_component_record(tpl: &[u8], c: &CloneSet, e: &Board) -> crate::Result<Vec<u8>> {
    let mut r = tpl.to_vec();
    let lf = |id: u8| -> crate::Result<u8> { Ok(id) };
    patch_record(Rec::Components, false, &mut r, &c.xf, &lf)?;
    let comp = e
        .component(c.id)
        .ok_or_else(|| err("copied component missing"))?;
    let src = comp
        .parameters
        .get("SourceDesignator")
        .cloned()
        .unwrap_or_else(|| comp.designator.clone());
    let mut t = r[4..].to_vec();
    set_or_add_key(&mut t, "UNIQUEID", &c.uid);
    set_or_add_key(&mut t, "SOURCEDESIGNATOR", &src);
    let text = String::from_utf8_lossy(&t).to_string();
    if text.contains("|SOURCEUNIQUEID=") {
        set_or_add_key(&mut t, "SOURCEUNIQUEID", "");
    }
    if text.contains("|UNIONINDEX=") {
        set_or_add_key(&mut t, "UNIONINDEX", "0");
    }
    if c.placed {
        // placed from this footprint for another schematic part: its own library, description and link, and no
        // item / vault link of the template
        component_model_keys(&mut t, comp, &c.uid, e);
        for k in ["ITEMGUID", "ITEMREVISIONGUID", "VAULTGUID"] {
            if text.contains(&format!("|{k}=")) {
                set_or_add_key(&mut t, k, "");
            }
        }
    }
    r.truncate(4);
    r.extend_from_slice(&t);
    refresh_len(&mut r, Framing::Text);
    Ok(r)
}

/// Side records of added free pads (QUEUE Q-071, Place › Pad on a board): one `UniqueIDPrimitiveInformation` entry per
/// pad (`|PRIMITIVEINDEX=<pad>|PRIMITIVEOBJECTID=Pad|UNIQUEID=<8 new letters>` – the form of the file's first pad
/// entry; every pad of the corpus boards has one, free pads too), only where the file keeps pad entries. The
/// `PrimitiveGuids` entries are added by `renumber_side_streams`; no `PadViaCacheLibraryLinksSection` entry (a new
/// free pad has no pad library link – that the reference tool accepts this is UNVERIFIED).
fn added_pad_side_records(
    streams: &mut [(String, Vec<u8>)],
    added: &[tr_model::PadId],
    e: &Board,
) -> crate::Result<()> {
    let Some(si) = streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == "UniqueIDPrimitiveInformation/Data")
    else {
        return Ok(());
    };
    let data = streams[si].1.clone();
    let Some((a, b)) = frames(&data, Framing::Text)
        .into_iter()
        .find(|(a, b)| String::from_utf8_lossy(&data[a + 4..*b]).contains("PRIMITIVEOBJECTID=Pad"))
    else {
        return Ok(());
    };
    let pad_pos: HashMap<u64, usize> = e
        .pads()
        .iter()
        .enumerate()
        .map(|(k, p)| (p.id.0, k))
        .collect();
    let mut taken = file_uids(streams);
    let mut add = Vec::new();
    for id in added {
        let ix = *pad_pos
            .get(&id.0)
            .ok_or_else(|| err("added pad missing from the edited board"))?;
        let uid = fresh_uid(id.0 ^ 0x5041_4400, &mut taken);
        let mut t = data[a + 4..b].to_vec();
        set_key(&mut t, "PRIMITIVEINDEX", |_| ix.to_string())?;
        set_key(&mut t, "UNIQUEID", |_| uid.clone())?;
        let mut r = data[a..a + 4].to_vec();
        r.extend_from_slice(&t);
        refresh_len(&mut r, Framing::Text);
        add.extend_from_slice(&r);
    }
    streams[si].1.extend_from_slice(&add);
    Ok(())
}

/// Side records of component copies (UX baseline gap 7b): the template's `PrimitiveParameters` groups (new
/// `Component#<index>` / `PRIMITIVEID`), one `UniqueIDPrimitiveInformation` pad entry (new `UNIQUEID`) and one
/// `PadViaCacheLibraryLinksSection` entry (the template pad's library link) per copied pad – each only where the file
/// keeps such entries for the template.
fn clone_side_records(
    streams: &mut [(String, Vec<u8>)],
    clones: &[CloneSet],
    orig: &Board,
    e: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<()> {
    let _ = (orig, map);
    let pad_pos: HashMap<u64, usize> = e
        .pads()
        .iter()
        .enumerate()
        .map(|(k, p)| (p.id.0, k))
        .collect();
    let mut taken = file_uids(streams);
    for c in clones {
        taken.insert(c.uid.clone());
    }
    let find = |streams: &mut [(String, Vec<u8>)], key: &str| -> Option<usize> {
        streams
            .iter()
            .position(|(n, _)| n.trim_start_matches('/') == key)
    };
    // PrimitiveParameters: groups = head record (PRIMITIVEID, ID=Component#n, COUNT=k) + k records; header = groups
    if let Some(si) = find(streams, "PrimitiveParameters/Data") {
        let data = streams[si].1.clone();
        let fr = frames(&data, Framing::Text);
        let mut add = Vec::new();
        let mut groups = 0u32;
        for c in clones {
            // a library footprint has no parameter group in this file
            let Tpl::File(ti) = c.tpl else {
                continue;
            };
            let want = format!("|ID=Component#{ti}|");
            let mut i = 0;
            while i < fr.len() {
                let (a, b) = fr[i];
                let text = String::from_utf8_lossy(&data[a + 4..b]).to_string();
                if !text.contains("PRIMITIVEID=") {
                    i += 1;
                    continue;
                }
                let n: usize = text
                    .split('|')
                    .find_map(|kv| kv.strip_prefix("COUNT="))
                    .and_then(|v| v.trim_end_matches('\0').trim().parse().ok())
                    .unwrap_or(0);
                if text.contains(&want) {
                    let mut t = data[a + 4..b].to_vec();
                    set_key(&mut t, "PRIMITIVEID", |_| c.uid.clone())?;
                    set_key(&mut t, "ID", |_| format!("Component#{}", c.index))?;
                    let mut r = data[a..a + 4].to_vec();
                    r.extend_from_slice(&t);
                    refresh_len(&mut r, Framing::Text);
                    add.extend_from_slice(&r);
                    for (a2, b2) in fr.iter().skip(i + 1).take(n) {
                        add.extend_from_slice(&data[*a2..*b2]);
                    }
                    groups += 1;
                }
                i += 1 + n;
            }
        }
        if groups > 0 {
            streams[si].1.extend_from_slice(&add);
            if let Some(hi) = find(streams, "PrimitiveParameters/Header") {
                let h = &mut streams[hi].1;
                if h.len() >= 4 {
                    let n = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) + groups;
                    h[0..4].copy_from_slice(&n.to_le_bytes());
                }
            }
        }
    }
    // pad unique ids: `|PRIMITIVEINDEX=<pad>|PRIMITIVEOBJECTID=Pad|UNIQUEID=<8 letters>` (header counted by
    // `renumber_side_streams`)
    if let Some(si) = find(streams, "UniqueIDPrimitiveInformation/Data") {
        let data = streams[si].1.clone();
        let fr = frames(&data, Framing::Text);
        let mut by_pad: HashMap<usize, (usize, usize)> = HashMap::new();
        for (a, b) in &fr {
            let text = String::from_utf8_lossy(&data[a + 4..*b]).to_string();
            if !text.contains("PRIMITIVEOBJECTID=Pad") {
                continue;
            }
            if let Some(ix) = text
                .split('|')
                .find_map(|kv| kv.strip_prefix("PRIMITIVEINDEX="))
                .and_then(|v| v.trim_end_matches('\0').parse::<usize>().ok())
            {
                by_pad.insert(ix, (*a, *b));
            }
        }
        let mut add = Vec::new();
        for c in clones {
            for &(rec, ix, pid) in &c.parts {
                if rec != Rec::Pads {
                    continue;
                }
                let Some(&(a, b)) = by_pad.get(&ix) else {
                    continue;
                };
                let new_ix = pad_pos[&pid.0];
                let uid = fresh_uid(pid.0, &mut taken);
                let mut t = data[a + 4..b].to_vec();
                set_key(&mut t, "PRIMITIVEINDEX", |_| new_ix.to_string())?;
                set_key(&mut t, "UNIQUEID", |_| uid.clone())?;
                let mut r = data[a..a + 4].to_vec();
                r.extend_from_slice(&t);
                refresh_len(&mut r, Framing::Text);
                add.extend_from_slice(&r);
            }
        }
        streams[si].1.extend_from_slice(&add);
    }
    // pad / via library links: 10-byte entries `u8 0 | u32 index | u8 kind (2 pad, 3 via) | u32 cache entry`; a new
    // pad's entry goes after the last pad entry
    if let Some(si) = find(streams, "PadViaCacheLibraryLinksSection/Data") {
        let data = streams[si].1.clone();
        if data.len().is_multiple_of(10) {
            let ents: Vec<&[u8]> = data.chunks(10).collect();
            let idx = |e: &[u8]| u32::from_le_bytes([e[1], e[2], e[3], e[4]]) as usize;
            let mut new = Vec::new();
            for c in clones {
                for &(rec, ix, pid) in &c.parts {
                    if rec != Rec::Pads {
                        continue;
                    }
                    if let Some(t) = ents.iter().find(|e| e[5] == 2 && idx(e) == ix) {
                        let mut x = t.to_vec();
                        x[1..5].copy_from_slice(&(pad_pos[&pid.0] as u32).to_le_bytes());
                        new.push(x);
                    }
                }
            }
            if !new.is_empty() {
                let at = ents.iter().rposition(|e| e[5] == 2).map_or(0, |p| p + 1);
                let mut out: Vec<u8> = Vec::with_capacity(data.len() + new.len() * 10);
                for e in &ents[..at] {
                    out.extend_from_slice(e);
                }
                for x in &new {
                    out.extend_from_slice(x);
                }
                for e in &ents[at..] {
                    out.extend_from_slice(e);
                }
                let n = (out.len() / 10) as u32;
                streams[si].1 = out;
                if let Some(hi) = find(streams, "PadViaCacheLibraryLinksSection/Header") {
                    let h = &mut streams[hi].1;
                    if h.len() >= 4 {
                        h[0..4].copy_from_slice(&n.to_le_bytes());
                    }
                }
            }
        }
    }
    Ok(())
}

fn err(m: impl Into<String>) -> crate::Error {
    crate::Error::Format(m.into())
}

/// Rigid transform of a record: rotate by `theta` about `pivot`, then shift by `d`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Xf {
    pivot: Point,
    theta: Angle,
    d: Point,
    /// Flip to the other side first (R3 `L`): mirror in X about this axis, layers to the opposite side.
    mirror: Option<Coord>,
}

impl Xf {
    fn shift(d: Point) -> Xf {
        Xf {
            pivot: Point::ORIGIN,
            theta: 0.0,
            d,
            mirror: None,
        }
    }
    /// Angles change (rotation or mirror).
    fn turns(&self) -> bool {
        self.theta != 0.0 || self.mirror.is_some()
    }
    fn p(&self, p: Point) -> Point {
        let p = match self.mirror {
            Some(ax) => p.mirrored_x(ax),
            None => p,
        };
        let q = if self.theta == 0.0 {
            p
        } else {
            p.rotated(self.pivot, self.theta)
        };
        q + self.d
    }
    fn a(&self, a: Angle) -> Angle {
        let a = if self.mirror.is_some() { -a } else { a };
        if self.theta == 0.0 && self.mirror.is_none() {
            a
        } else {
            norm_deg(a + self.theta)
        }
    }
    /// A component's / pad's rotation: RefEDA stores a flipped part as 180° − θ (tr-model 0.13.1 `flip_component`,
    /// oracle R20261103T0108), then the rotation is added.
    fn a_part(&self, a: Angle) -> Angle {
        match self.mirror {
            Some(_) => norm_deg(180.0 - a + self.theta),
            None => self.a(a),
        }
    }
    /// A 3D body's rotation about Z: a flipped body is turned over, rotation[2] + 180° (tr-model 0.13.1, L3D 8).
    fn a_body(&self, a: Angle) -> Angle {
        match self.mirror {
            Some(_) => norm_deg(a + 180.0 + self.theta),
            None => self.a(a),
        }
    }
    /// An arc's (start, end) angles: mirrored arcs run the other way, so start and end swap.
    fn arc(&self, s: Angle, e: Angle) -> (Angle, Angle) {
        if self.mirror.is_some() {
            (self.a(180.0 + e), self.a(180.0 + s))
        } else {
            (self.a(s), self.a(e))
        }
    }
    /// The same transform on RefEDA i32 units.
    fn raw(&self, x: i64, y: i64) -> (i64, i64) {
        let q = self.p(Point::new(from_refeda(x), from_refeda(y)));
        (to_refeda(q.x), to_refeda(q.y))
    }
}

/// The parts of a component with everything that may differ between a component and its pasted copy cleared: ids,
/// owner, nets, SmartUnion membership, designator / comment strings; a region's custom-pad link as the pad's position
/// in the list.
fn parts_key(p: &tr_model::ComponentParts) -> tr_model::ComponentParts {
    let mut p = p.clone();
    let pad_ix: HashMap<tr_model::PadId, usize> =
        p.pads.iter().enumerate().map(|(k, x)| (x.id, k)).collect();
    for x in &mut p.pads {
        (x.id, x.component, x.net) = (tr_model::PadId(0), None, None);
    }
    for x in &mut p.tracks {
        (x.id, x.component, x.net, x.union_index) = (tr_model::TrackId(0), None, None, 0);
    }
    for x in &mut p.arcs {
        (x.id, x.component, x.net, x.union_index) = (tr_model::ArcId(0), None, None, 0);
    }
    for x in &mut p.fills {
        (x.id, x.component, x.net) = (tr_model::FillId(0), None, None);
    }
    for x in &mut p.regions {
        (x.id, x.component, x.net) = (tr_model::RegionId(0), None, None);
        x.pad = x
            .pad
            .map(|q| tr_model::PadId(pad_ix.get(&q).map_or(u64::MAX, |k| *k as u64)));
    }
    for x in &mut p.texts {
        (x.id, x.component) = (tr_model::TextId(0), None);
        if x.role != tr_model::TextRole::Free {
            x.text.clear();
        }
    }
    for x in &mut p.bodies {
        (x.id, x.component) = (tr_model::BodyId(0), None);
    }
    for x in &mut p.vias {
        (x.id, x.component, x.net) = (tr_model::ViaId(0), None, None);
        // the mask opening of a "from rule" via is what the rules of its board say, not a property of the copy
        if x.solder_mask == tr_model::Expansion::FromRules {
            (x.tented_top, x.tented_bottom) = (false, false);
        }
    }
    p.copper = 0;
    p
}

/// The transform that turns file component `t` (parts `tp`) into the added copy `c` (parts `cp`), if the copy's
/// primitives are exactly the template's moved / rotated like the component (rebuilt with the model's own
/// operations on a scratch board and the file-grid rounding of a rotation, as for a moved component).
fn clone_xf(
    t: &tr_model::Component,
    tp: &tr_model::ComponentParts,
    c: &tr_model::Component,
    cp: &tr_model::ComponentParts,
    copper: u8,
) -> Option<Xf> {
    if tp.len() != cp.len() {
        return None;
    }
    let mut m = BoardBuilder::new(copper.max(2), 0);
    let id = m.add_component_copy(t, tp);
    // on the other side (QUEUE Q-044: a part placed from a library and flipped before the first save): mirrored
    // about the template's reference point first, as a flipped component of the file is
    let mirror = (t.side != c.side).then_some(t.position.x);
    if let Some(ax) = mirror {
        m.flip_component(id, ax);
    }
    let rot = m.board().component(id).map_or(t.rotation, |x| x.rotation);
    let theta = norm_deg(c.rotation - rot);
    if theta != 0.0 {
        m.rotate_component(id, t.position, theta);
        snap_component_to_file_grid(&mut m, id);
    }
    let d = c.position - t.position;
    m.translate(id, d);
    let mp = m.board().component_parts(id);
    (parts_key(&mp) == parts_key(cp)).then_some(Xf {
        pivot: t.position,
        theta,
        d,
        mirror,
    })
}

/// `p` without the component's own designator / comment strings (texts with a role that are not the footprint's
/// `.Designator` / `.Comment` special strings), and those strings.
fn split_own_texts(
    p: &tr_model::ComponentParts,
) -> (tr_model::ComponentParts, Vec<tr_model::TextId>) {
    let own = |t: &tr_model::Text| t.role != tr_model::TextRole::Free && !t.text.starts_with('.');
    let mut q = p.clone();
    let ids = q.texts.iter().filter(|t| own(t)).map(|t| t.id).collect();
    q.texts.retain(|t| !own(t));
    (q, ids)
}

fn same_ids(orig: &Board, e: &Board) -> crate::Result<()> {
    macro_rules! ids {
        ($($store:ident),*) => {$(
            let a: Vec<u64> = orig.$store().iter().map(|x| tr_model::ObjectId::from(x.id).0).collect();
            let b: Vec<u64> = e.$store().iter().map(|x| tr_model::ObjectId::from(x.id).0).collect();
            // added components (and their bodies) are appended after the file's own (UX baseline gap 7b – see `plan`)
            if !b.starts_with(&a) || b[a.len()..].iter().any(|n| a.last().is_some_and(|l| n <= l)) {
                return Err(err(format!(
                    "PcbDoc writer v1 saves moves / rotations and added / deleted tracks, arcs and vias only: {} were added or removed",
                    stringify!($store)
                )));
            }
        )*};
    }
    ids!(components, bodies);
    // polygons: added ones (board Place › Polygon Pour, UX baseline gap 8) are appended, deleted ones dropped
    // (UX baseline gap 8d) – see `plan`
    Ok(())
}

/// Added / deleted tracks and vias (writer v1).
#[derive(Debug, Default)]
struct Structure {
    add_tracks: Vec<tr_model::TrackId>,
    add_vias: Vec<tr_model::ViaId>,
    /// Added / dropped free arcs (Place › Arc, R3).
    add_arcs: Vec<tr_model::ArcId>,
    del_arcs: std::collections::BTreeSet<usize>,
    /// Added / dropped free fills (board Place › Fill, P, F – UX baseline gap 8).
    add_fills: Vec<tr_model::FillId>,
    del_fills: std::collections::BTreeSet<usize>,
    /// Added / dropped free texts (board Place › String, P, S – UX baseline gap 8).
    add_texts: Vec<tr_model::TextId>,
    del_texts: std::collections::BTreeSet<usize>,
    /// record indices to drop per stream
    del_tracks: std::collections::BTreeSet<usize>,
    del_vias: std::collections::BTreeSet<usize>,
    /// Components6 record → (key, TRUE/FALSE) for show-designator / show-comment changes (NAMEON / COMMENTON).
    comp_flags: HashMap<usize, Vec<(&'static str, bool)>>,
    /// Components6 record → (key, value) for the schematic link of a component (writer v6, QUEUE Q-044):
    /// `SOURCEUNIQUEID` / `SOURCEHIERARCHICALPATH` – the only `SOURCE…` keys the reader puts nowhere else.
    comp_keys: HashMap<usize, Vec<(&'static str, String)>>,
    /// Components6 record → the component's own parameter list (writer v8, QUEUE Q-054 phase 6: Change Component
    /// Parameters); its `PrimitiveParameters` group is rewritten by `pcbwrite_params`.
    comp_params: std::collections::BTreeMap<usize, (String, Vec<(String, String)>)>,
    /// Nets6 record index → new name (writer v6, QUEUE Q-044 Change Net Name): every primitive keeps its net index,
    /// so renaming a net is one key in one record.
    net_names: std::collections::BTreeMap<usize, String>,
    /// Nets6 record index → (key, value) of the net's connection-line switches (QUEUE Q-093): `VISIBLE` (Hide
    /// Connections), `LOOPREMOVAL` and `COLOR`; value `None` removes the key (R-Q-123: colour back to Default).
    net_keys: std::collections::BTreeMap<usize, Vec<(&'static str, Option<String>)>>,
    /// Re-poured polygons (writer v2): file polygon index (position in `Polygons6`) → polygon. Their fill records in
    /// `Regions6` / `ShapeBasedRegions6` are dropped and the new fill appended.
    fills: std::collections::BTreeMap<u16, tr_model::PolygonId>,
    /// Region record indices dropped (old fill records of the re-poured polygons; same in both region streams).
    del_regions: std::collections::BTreeSet<usize>,
    /// Region records added (new fill shapes + added free regions; same in both region streams).
    add_regions: usize,
    /// Added free solid regions (board Place › Solid Region, P, R – UX baseline gap 8): appended at the end of both
    /// region streams (dropped free regions go into `del_regions`).
    add_free_regions: Vec<tr_model::RegionId>,
    /// Added polygon pours (board Place › Polygon Pour, P, G – UX baseline gap 8): a `Polygons6` record each
    /// (appended, file polygon index = old count + k) and their solid fill records in both region streams.
    add_polys: Vec<tr_model::PolygonId>,
    /// Polygon pours of the file whose record changes (writer v7, Q-043: outline, net, layer, name, settings): file
    /// polygon index → polygon. They are in `fills` too – their fill records are replaced like a repour's.
    mod_polys: std::collections::BTreeMap<u16, tr_model::PolygonId>,
    /// Of those, the pours moved to another layer: their old fill records are no template for the new ones.
    relayer_polys: std::collections::BTreeSet<u16>,
    /// File polygon indices (positions in `Polygons6`) of deleted polygon pours (UX baseline gap 8d): their records and
    /// their fill records in both region streams are dropped; later polygon indices (record heads, `PrimitiveGuids`
    /// 0x040A, `UniqueIDPrimitiveInformation`) are renumbered.
    del_polys: std::collections::BTreeSet<usize>,
    /// Dimensions added in the editor (board Place › Dimension › Linear – UX baseline gap 8): indices into
    /// `Board::dimensions`, appended to `Dimensions6` with their file records.
    add_dims: Vec<usize>,
    /// `Dimensions6` record indices of deleted file dimensions (UX baseline gap 8e): dropped, later records and their
    /// `PrimitiveGuids` 0x050B entries renumbered.
    del_dims: std::collections::BTreeSet<usize>,
    /// Moved file dimensions (UX baseline gap 8e slice 2): `Dimensions6` record index → shift; their coordinate keys
    /// are shifted in place.
    move_dims: std::collections::BTreeMap<usize, Point>,
    /// Added dimensions moved after placement: index into `Board::dimensions` → shift of their editor record.
    add_dims_shift: HashMap<usize, Point>,
    /// File dimensions edited in Properties (QUEUE Q-024): `Dimensions6` record index → (index into
    /// `Board::dimensions`, the edited record); written in place of the old record.
    edit_dims: DimEdits,
    /// Old region record index → number of new fill records written right BEFORE it (RefEDA's own repour keeps a
    /// polygon's fill records where the old ones were; fill records appended at the end of the stream are dropped
    /// by RefEDA on load – oracle R20261102T1725).
    region_ins: std::collections::BTreeMap<usize, usize>,
    /// Added free pads (a copy of a pad record of the same file with the same pad definition) and dropped free pads
    /// (writer v2 – only in files whose PrimitiveGuids / UniqueID streams hold no pad entries: library footprints).
    add_pads: Vec<tr_model::PadId>,
    del_pads: std::collections::BTreeSet<usize>,
    /// Pads6 record → new designator of a free pad (name block replaced; writer v2).
    pad_names: HashMap<usize, String>,
    /// Property edits of free tracks / arcs and vias (PCB Properties panel, writer v3): (stream, record) → patch.
    props: HashMap<(Rec, usize), PropPatch>,
    /// Texts6 record → new string (designator / comment / free text edits, writer v4): the record's string block is
    /// replaced and its `WideStrings6` entry (geometry byte 115) rewritten.
    text_strings: HashMap<usize, String>,
    /// Added components (UX baseline gap 7b – component paste): copies of file components, see [`AddComp`].
    add_comps: Vec<AddComp>,
    /// `PrimitiveGuids` entries to append per kind for the records of the component copies (set by `write_pcbdoc`).
    clone_guids: HashMap<u32, usize>,
}

/// A component added in the editor as a copy of a component of the file (UX baseline gap 7b – Edit › Paste of a
/// component): its records are copies of the template's records in every stream (component, pads, tracks, arcs,
/// fills, regions, texts, 3D bodies, parameter groups, pad unique ids / GUIDs / library links) moved by `xf`, with the
/// new component index, the copy's nets and its designator / comment strings.
#[derive(Debug, Clone)]
struct AddComp {
    id: tr_model::ComponentId,
    /// Where the copy's records come from: a component of the file or a library footprint (QUEUE Q-044).
    tpl: Tpl,
    xf: Xf,
    /// `Some`: placed from a footprint – the component's designator / comment strings are written as new text
    /// records (not copies of template texts) and its record says what the model says (library, description,
    /// schematic link). `None`: a plain copy of a file component.
    own_texts: Option<Vec<tr_model::TextId>>,
}

/// New field values of one binary record: i32 values at body offsets (RefEDA units), optional layer byte and net index.
#[derive(Debug, Clone, Default)]
struct PropPatch {
    i32s: Vec<(usize, i64)>,
    /// f64 fields (body offset, value) – fill rotation (UX baseline gap 8b).
    f64s: Vec<(usize, f64)>,
    /// byte fields (body offset, value) – string mirror (UX baseline gap 8c).
    u8s: Vec<(usize, u8)>,
    layer: Option<u8>,
    net: Option<u16>,
    /// Locked / unlocked (Properties › Locked, R3): the head flag bit [`crate::pcbdoc::PRIM_UNLOCKED`].
    locked: Option<bool>,
    /// Changed solder / paste mask of a pad or via (Q-284).
    masks: Option<masks::MaskPatch>,
}

impl Structure {
    /// No record is added or dropped (flag patches do not count).
    fn is_empty(&self) -> bool {
        self.add_tracks.is_empty()
            && self.add_vias.is_empty()
            && self.add_arcs.is_empty()
            && self.del_arcs.is_empty()
            && self.add_fills.is_empty()
            && self.del_fills.is_empty()
            && self.add_texts.is_empty()
            && self.del_texts.is_empty()
            && self.del_tracks.is_empty()
            && self.del_vias.is_empty()
            && self.fills.is_empty()
            && self.add_free_regions.is_empty()
            && self.add_polys.is_empty()
            && self.del_polys.is_empty()
            && self.add_dims.is_empty()
            && self.del_dims.is_empty()
            && self.move_dims.is_empty()
            && self.edit_dims.is_empty()
            && self.del_regions.is_empty()
            && self.add_pads.is_empty()
            && self.del_pads.is_empty()
            && self.add_comps.is_empty()
            && self.mod_polys.is_empty()
    }
}

/// First difference between two boards ignoring the objects' own ids (ids are assigned in reading order, so a file
/// with added / deleted records reads back with other ids; references such as `component` are still compared).
pub fn board_difference_by_value(a: &Board, b: &Board) -> Option<String> {
    // object references by id that shift when objects are added before them in the read order: a region's custom-pad
    // link (`Region::pad`, 0.16.0) is compared as the pad's ordinal in its board (R20261105T1211: an added arc moved
    // every later PadId by one and the self-check refused the save)
    fn norm_ref<T: std::any::Any>(o: &mut T, brd: &Board) {
        // the owner component as its ordinal too: a pasted component (UX baseline gap 7b) gets a late id in the
        // editor but is read back in its record position
        let ord = |c: &mut Option<tr_model::ComponentId>| {
            if let Some(x) = *c {
                let k = brd
                    .components()
                    .iter()
                    .position(|q| q.id == x)
                    .unwrap_or(usize::MAX);
                *c = Some(tr_model::ComponentId(k as u64));
            }
        };
        let any = o as &mut dyn std::any::Any;
        if let Some(x) = any.downcast_mut::<tr_model::Pad>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::Track>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::Arc>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::Fill>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::Region>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::Text>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::ComponentBody>() {
            ord(&mut x.component);
        } else if let Some(x) = any.downcast_mut::<tr_model::Via>() {
            ord(&mut x.component);
        }
        // nets as their position in the board's net list: a net added in the editor (Q-059) has a late id there
        // but is read back in its record position
        let nord = |n: &mut Option<tr_model::NetId>| {
            if let Some(x) = *n {
                let k = brd
                    .nets()
                    .iter()
                    .position(|q| q.id == x)
                    .unwrap_or(usize::MAX);
                *n = Some(tr_model::NetId(k as u64));
            }
        };
        let any = o as &mut dyn std::any::Any;
        if let Some(x) = any.downcast_mut::<tr_model::Pad>() {
            nord(&mut x.net);
        } else if let Some(x) = any.downcast_mut::<tr_model::Track>() {
            nord(&mut x.net);
        } else if let Some(x) = any.downcast_mut::<tr_model::Arc>() {
            nord(&mut x.net);
        } else if let Some(x) = any.downcast_mut::<tr_model::Via>() {
            nord(&mut x.net);
        } else if let Some(x) = any.downcast_mut::<tr_model::Fill>() {
            nord(&mut x.net);
        } else if let Some(x) = any.downcast_mut::<tr_model::Region>() {
            nord(&mut x.net);
        } else if let Some(x) = any.downcast_mut::<tr_model::Polygon>() {
            nord(&mut x.net);
        }
        if let Some(t) = (o as &mut dyn std::any::Any).downcast_mut::<tr_model::Track>() {
            // Q-121: the pour of a hatch track as the polygon's ordinal (an added pour gets a late id)
            if let Some(p) = t.pour {
                let k = brd.polygons().iter().position(|q| q.id == p);
                t.pour = Some(tr_model::PolygonId(k.unwrap_or(usize::MAX) as u64));
            }
        }
        if let Some(r) = (o as &mut dyn std::any::Any).downcast_mut::<tr_model::Region>() {
            if let Some(p) = r.pad {
                let k = brd
                    .pads()
                    .iter()
                    .position(|q| q.id == p)
                    .unwrap_or(usize::MAX);
                r.pad = Some(tr_model::PadId(k as u64));
            }
        }
    }
    macro_rules! cmp {
        ($($s:ident : $T:ident),*) => {$(
            let x: Vec<_> = a.$s().iter().map(|o| { let mut o = o.clone(); o.id = tr_model::$T(0); norm_ref(&mut o, a); o }).collect();
            let y: Vec<_> = b.$s().iter().map(|o| { let mut o = o.clone(); o.id = tr_model::$T(0); norm_ref(&mut o, b); o }).collect();
            if x.len() != y.len() {
                return Some(format!("{}: {} vs {} objects", stringify!($s), x.len(), y.len()));
            }
            for (p, q) in x.iter().zip(&y) {
                if p != q {
                    return Some(format!("{}: {:?} vs {:?}", stringify!($s), p, q));
                }
            }
        )*};
    }
    cmp!(components: ComponentId, pads: PadId, tracks: TrackId, arcs: ArcId, vias: ViaId, fills: FillId,
        regions: RegionId, polygons: PolygonId, texts: TextId, bodies: BodyId);
    dimension_difference(a, b)
}

/// First difference of the dimension objects (layer, kind, generated lines and text), if any.
fn dimension_difference(a: &Board, b: &Board) -> Option<String> {
    let (x, y) = (a.dimensions(), b.dimensions());
    if x.len() != y.len() {
        return Some(format!("dimensions: {} vs {} objects", x.len(), y.len()));
    }
    x.iter()
        .zip(y)
        .find(|(p, q)| p != q)
        .map(|(p, q)| format!("dimensions: {p:?} vs {q:?}"))
}

/// First difference between two boards (object for object), if any.
pub fn board_difference(a: &Board, b: &Board) -> Option<String> {
    macro_rules! cmp {
        ($($s:ident),*) => {$(
            let x: Vec<_> = a.$s().iter().collect();
            let y: Vec<_> = b.$s().iter().collect();
            if x.len() != y.len() {
                return Some(format!("{}: {} vs {} objects", stringify!($s), x.len(), y.len()));
            }
            for (p, q) in x.iter().zip(&y) {
                if p != q {
                    return Some(format!("{}: {:?} vs {:?}", stringify!($s), p, q));
                }
            }
        )*};
    }
    cmp!(components, pads, tracks, arcs, vias, fills, regions, polygons, texts, bodies);
    dimension_difference(a, b)
}

/// Body of a `Rules6` record from its key / value pairs: `|K=V|K=V…` + NUL (every corpus record has exactly this
/// form – 286 of 286 rebuild byte for byte). A text the single-byte code page or the record syntax cannot hold is
/// refused.
fn rule_body(raw: &[(String, String)]) -> crate::Result<Vec<u8>> {
    let mut out = Vec::new();
    for (k, v) in raw {
        if k.contains(['|', '=', '\0']) || v.contains(['|', '\0']) {
            return Err(err(format!(
                "rule record: \"{k}\" has a value the file format cannot store (| or NUL)"
            )));
        }
        out.push(b'|');
        for c in k.chars().chain(std::iter::once('=')).chain(v.chars()) {
            out.push(crate::records::cp1252_encode(c).ok_or_else(|| {
                err(format!(
                    "rule record: \"{k}\" has the character {c:?} the file's code page cannot store"
                ))
            })?);
        }
    }
    out.push(0);
    Ok(out)
}

/// One `Rules6` record: u16 kind ordinal, u32 body length, body.
fn rule_record(ordinal: u16, raw: &[(String, String)]) -> crate::Result<Vec<u8>> {
    let body = rule_body(raw)?;
    let mut out = ordinal.to_le_bytes().to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    Ok(out)
}

/// Design rules (Q-041 phase 2): `Rules6/Data` is rebuilt only when a rule's record differs from the file. An untouched
/// rule keeps its record bytes; an edited rule's record is rebuilt from `Rule::raw` (key order kept, only the touched
/// values differ); a deleted rule's record is dropped; an added rule (a record cloned in the model) is written where
/// [`crate::pcbwrite_rules::added_rules`] says, with a fresh `UNIQUEID` when it has none or one the file already uses.
/// `Rules6/Header` gets the count.
fn patch_rules(
    streams: &mut Vec<(String, Vec<u8>)>,
    orig: &Board,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
    stats: &mut PcbWriteStats,
) -> crate::Result<()> {
    let (front, back) = crate::pcbwrite_rules::added_rules(edited, map);
    let same = |id: &tr_model::RuleId| match (orig.rules().get(*id), edited.rules().get(*id)) {
        (Some(a), Some(b)) => a.raw == b.raw,
        _ => false,
    };
    if front.is_empty() && back.is_empty() && map.rules.iter().all(same) {
        return Ok(());
    }
    let find = |streams: &[(String, Vec<u8>)]| {
        streams
            .iter()
            .position(|(n, _)| n.trim_start_matches('/') == "Rules6/Data")
    };
    let pos = match find(streams) {
        Some(pos) => pos,
        None => {
            // a board without the section (made by Add New before Q-114) gets an empty one, filled below
            if !map.rules.is_empty() {
                return Err(err("Rules6: rules were read but the stream is gone"));
            }
            streams.push(("/Rules6/Header".into(), 0u32.to_le_bytes().to_vec()));
            streams.push(("/Rules6/Data".into(), Vec::new()));
            streams.len() - 1
        }
    };
    let data = std::mem::take(&mut streams[pos].1);
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut taken = file_uids(streams);
    taken.extend(crate::pcbwrite_rules::file_rules(orig).map(|r| r.unique_id.clone()));
    let (mut i, mut ix, mut count) = (0usize, 0usize, 0u32);
    while i + 6 <= data.len() {
        let n = u32::from_le_bytes([data[i + 2], data[i + 3], data[i + 4], data[i + 5]]) as usize;
        let end = (i + 6 + n).min(data.len());
        let rec = &data[i..end];
        let id = map.rules.get(ix).copied();
        (i, ix) = (end, ix + 1);
        let (Some(o), Some(id)) = (id.and_then(|id| orig.rules().get(id)), id) else {
            return Err(err("Rules6: more records than rules read from the file"));
        };
        match edited.rules().get(id) {
            None => stats.deleted += 1,
            Some(e) if e.raw == o.raw => {
                out.extend_from_slice(rec);
                count += 1;
            }
            Some(e) => {
                // the record must be one this writer can reproduce, else an edit could change bytes nobody touched
                if rule_body(&o.raw).ok().as_deref() != Some(&rec[6..]) {
                    return Err(err(format!(
                        "rule \"{}\": its record has a form this version cannot rewrite – the edit is not saved",
                        o.name
                    )));
                }
                out.extend(rule_record(u16::from_le_bytes([rec[0], rec[1]]), &e.raw)?);
                stats.patched += 1;
                count += 1;
            }
        }
    }
    if i != data.len() || ix != map.rules.len() {
        return Err(err("Rules6: truncated stream"));
    }
    let mut head: Vec<u8> = Vec::new();
    for (k, r) in front.iter().chain(&back).enumerate() {
        let ordinal = r
            .ordinal
            .or_else(|| r.rule_type().info().map(|t| t.ordinal as u16))
            .ok_or_else(|| err(format!("rule \"{}\": unknown rule kind number", r.name)))?;
        let mut raw = r.raw.clone();
        if r.unique_id.is_empty() || taken.contains(&r.unique_id) {
            let uid = fresh_uid(0x52554c45 ^ (count as u64) << 8 ^ k as u64, &mut taken);
            tr_model::rule_record::set_key(&mut raw, "UNIQUEID", &uid);
        } else {
            taken.insert(r.unique_id.clone());
        }
        let to = if k < front.len() { &mut head } else { &mut out };
        to.extend(rule_record(ordinal, &raw)?);
        stats.added += 1;
        count += 1;
    }
    head.append(&mut out);
    streams[pos].1 = head;
    if let Some((_, h)) = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "Rules6/Header")
    {
        if h.len() >= 4 {
            h[..4].copy_from_slice(&count.to_le_bytes());
        }
    }
    stats.streams.push("Rules6/Data".into());
    Ok(())
}

/// Design Rule Checker options (Q-041 phase 5): the one record of `Design Rule Checker Options6/Data` is rebuilt
/// from the edited record only when the options changed, and only when the record in the file is one this writer
/// reproduces byte for byte from what was read (else an edit could change bytes nobody touched). The section's
/// `Header` is left alone (reference files carry 0 or 1 there). A file without the section (a board made by Add New
/// before Q-114 – the reader gave it the default record) gets the section, `Header` 1 + `Data`, with the first change.
fn patch_drc_options(
    streams: &mut Vec<(String, Vec<u8>)>,
    orig: &Board,
    edited: &Board,
    stats: &mut PcbWriteStats,
) -> crate::Result<()> {
    const NAME: &str = "Design Rule Checker Options6/Data";
    if orig.drc_options() == edited.drc_options() {
        return Ok(());
    }
    if edited.drc_options().raw.is_empty() {
        return Err(err(
            "Design Rule Checker options: the record was removed – not saved",
        ));
    }
    let Some(pos) = streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == NAME)
    else {
        let body = rule_body(&edited.drc_options().raw)?;
        let mut out = (body.len() as u32).to_le_bytes().to_vec();
        out.extend(body);
        streams.push((
            "/Design Rule Checker Options6/Header".into(),
            1u32.to_le_bytes().to_vec(),
        ));
        streams.push((format!("/{NAME}"), out));
        stats.patched += 1;
        stats.streams.push(NAME.into());
        return Ok(());
    };
    let data = &streams[pos].1;
    let n = if data.len() >= 4 {
        u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize
    } else {
        0
    };
    if data.len() != 4 + n || rule_body(&orig.drc_options().raw).ok().as_deref() != Some(&data[4..])
    {
        return Err(err(
            "Design Rule Checker options: the record has a form this version cannot rewrite – the change is not saved",
        ));
    }
    let body = rule_body(&edited.drc_options().raw)?;
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend(body);
    streams[pos].1 = out;
    stats.patched += 1;
    stats.streams.push(NAME.into());
    Ok(())
}

/// Snap grids (QUEUE Q-071) and snap guides (Q-075): the board record (`Board6/Data`, one text record) is rewritten
/// with the edited grid / guide pairs only when they changed; every other pair stays as read.
fn patch_grids(
    streams: &mut [(String, Vec<u8>)],
    orig: &Board,
    edited: &Board,
    stats: &mut PcbWriteStats,
) -> crate::Result<()> {
    const NAME: &str = "Board6/Data";
    if orig.grids() == edited.grids() && orig.guides() == edited.guides() {
        return Ok(());
    }
    let Some(pos) = streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == NAME)
    else {
        return Err(err(
            "the file has no board record – the grids cannot be saved into it",
        ));
    };
    let data = &streams[pos].1;
    let n = if data.len() >= 4 {
        u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize
    } else {
        0
    };
    if data.len() < 4 + n || n == 0 {
        return Err(err(
            "the board record has a form this version cannot rewrite – grids not saved",
        ));
    }
    let mut p = crate::records::parse_props(&data[4..4 + n]);
    if orig.grids() != edited.grids() {
        crate::pcbgrid::write_grids(&mut p, edited.grids());
    }
    if orig.guides() != edited.guides() {
        crate::pcbgrid::write_guides(&mut p, edited.guides());
    }
    let mut out = crate::records::write_text_record(&p);
    out.extend_from_slice(&data[4 + n..]);
    streams[pos].1 = out;
    stats.patched += 1;
    stats.streams.push(NAME.into());
    Ok(())
}

/// Board shape (QUEUE Q-043 phase 7, spec §2.3 / §11a): an edited outline is written twice, as the file holds it
/// twice – the vertex series of the board record (`Board6/Data`: replaced in place, every other key and the key
/// order kept) and the ring of the ONE `BoardRegions/Data` record (the same outline flattened, arcs as chords within
/// the record's `ARCRESOLUTION`; head and properties kept). A file with more than one board region (rigid-flex) is
/// refused – its regions are not ours to guess. A file without the `BoardRegions` stream gets the board record only.
fn patch_outline(
    streams: &mut [(String, Vec<u8>)],
    orig: &Board,
    edited: &Board,
    stats: &mut PcbWriteStats,
) -> crate::Result<()> {
    const NAME: &str = "Board6/Data";
    const REGIONS: &str = "BoardRegions/Data";
    if orig.outline() == edited.outline() {
        return Ok(());
    }
    let c = edited.outline();
    if c.len() < 2 || (c.len() < 3 && !c.has_arcs()) {
        return Err(err("a board shape needs ≥ 3 outline vertices"));
    }
    // the board regions first: nothing is written when they cannot be
    let region = match streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == REGIONS)
    {
        None => None,
        Some(pos) => {
            let data = &streams[pos].1;
            let fr = frames(data, Framing::Bin);
            if fr.len() != 1 {
                return Err(err(format!(
                    "the board has {} board regions (rigid-flex) – its shape cannot be saved by this version",
                    fr.len()
                )));
            }
            let rec = &data[fr[0].0..fr[0].1];
            let body = rec.get(5..).unwrap_or(&[]);
            let pl = u32_at(body, 18)?;
            let ring_at = 22 + pl;
            let n = u32_at(body, ring_at)?;
            let ring_end = ring_at + 4 + 16 * n;
            let props = crate::records::parse_props(
                body.get(22..ring_at)
                    .ok_or_else(|| err("board region record: properties"))?,
            );
            if body.len() < ring_end {
                return Err(err("board region record: ring"));
            }
            let tol = props
                .get("ARCRESOLUTION")
                .map(len_of)
                .filter(|t| *t > 0)
                .unwrap_or(tr_model::units::mil(0.5));
            let pts = c.flatten(tol);
            let mut out = rec[..5 + ring_at].to_vec();
            out.extend_from_slice(&(pts.len() as u32).to_le_bytes());
            for q in &pts {
                out.extend_from_slice(&(to_refeda(q.x) as f64).to_le_bytes());
                out.extend_from_slice(&(to_refeda(q.y) as f64).to_le_bytes());
            }
            // whatever follows the ring (nothing on the listed boards) stays
            out.extend_from_slice(&body[ring_end..]);
            refresh_len(&mut out, Framing::Bin);
            let mut new = data[..fr[0].0].to_vec();
            new.extend_from_slice(&out);
            new.extend_from_slice(&data[fr[0].1..]);
            Some((pos, new))
        }
    };
    let Some(pos) = streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == NAME)
    else {
        return Err(err(
            "the file has no board record – the board shape cannot be saved into it",
        ));
    };
    let data = &streams[pos].1;
    let n = if data.len() >= 4 {
        u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize
    } else {
        0
    };
    if data.len() < 4 + n || n == 0 {
        return Err(err(
            "the board record has a form this version cannot rewrite – board shape not saved",
        ));
    }
    let body = with_outline_series(&data[4..4 + n], &outline_series(c)?)?;
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&body);
    out.extend_from_slice(&data[4 + n..]);
    streams[pos].1 = out;
    stats.patched += 1;
    stats.streams.push(NAME.into());
    if let Some((pos, new)) = region {
        streams[pos].1 = new;
        stats.streams.push(REGIONS.into());
    }
    Ok(())
}

/// First difference between the file rules of a re-read board and the edited one (records compared key by key; a
/// rule the editor added without a unique id may come back with any).
fn rules_difference(
    back: &Board,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> Option<String> {
    let (front, behind) = crate::pcbwrite_rules::added_rules(edited, map);
    let want: Vec<&tr_model::Rule> = front
        .into_iter()
        .chain(map.rules.iter().filter_map(|id| edited.rules().get(*id)))
        .chain(behind)
        .collect();
    let got: Vec<&tr_model::Rule> = crate::pcbwrite_rules::file_rules(back).collect();
    if want.len() != got.len() {
        return Some(format!("rules: {} vs {} records", got.len(), want.len()));
    }
    want.iter().zip(&got).find_map(|(w, g)| {
        let strip = |r: &tr_model::Rule| -> Vec<(String, String)> {
            r.raw
                .iter()
                .filter(|(k, _)| !(w.unique_id.is_empty() && k.eq_ignore_ascii_case("UNIQUEID")))
                .cloned()
                .collect()
        };
        (strip(w) != strip(g)).then(|| format!("rule \"{}\": record differs after writing", w.name))
    })
}

/// (stream, record index) → transform for every changed object, after checking that the edit is a set of component
/// moves / rotations and free-primitive moves (rebuilt with the model's own operations and compared).
#[allow(clippy::type_complexity)]
fn plan(
    orig: &Board,
    e: &Board,
    map: &crate::pcbdoc::SourceMap,
    donors: &Donors,
) -> crate::Result<(HashMap<(Rec, usize), Xf>, Structure)> {
    same_ids(orig, e)?;
    let mut st = Structure::default();
    // added components (UX baseline gap 7b): each must be a copy of a file component – same footprint, side, kind,
    // parameters and primitives (moved / rotated with the component; nets, designator / comment strings may differ)
    let n_oc = orig.components().len();
    let mut added_owner: std::collections::HashSet<tr_model::ComponentId> = Default::default();
    for c in e.components().iter().skip(n_oc) {
        let ep = e.component_parts(c.id);
        let same_fields = |t: &tr_model::Component| {
            let strip = |x: &tr_model::Component| {
                let mut x = x.clone();
                x.parameters.remove("SourceDesignator");
                (
                    x.footprint,
                    x.library,
                    x.side,
                    x.locked,
                    x.height,
                    x.parameters,
                    x.kind,
                    // the list itself may differ: the copy's own group is written from the board (Q-054 phase 6)
                    x.user_parameters.is_some(),
                )
            };
            strip(t) == strip(c)
        };
        // (1) a plain copy of a file component (Edit › Paste): every primitive, the placed strings included
        // (a copy has no schematic link of its own – the record of a plain copy is written with the link cut; a part
        // WITH a link that an update places next to one of the same footprint goes through (2), Q-096)
        let linked = c.source.as_ref().is_some_and(|s| !s.unique_id.is_empty());
        let mut found: Option<(Tpl, Xf, Option<Vec<tr_model::TextId>>)> = None;
        for (ti, t) in orig.components().iter().enumerate() {
            if linked || !same_fields(t) {
                continue;
            }
            let tp = orig.component_parts(t.id);
            if let Some(xf) = clone_xf(t, &tp, c, &ep, orig.copper_count()) {
                found = Some((Tpl::File(ti), xf, None));
                break;
            }
        }
        // (2) placed from a footprint (QUEUE Q-044, Engineering Change Order): the footprint's primitives moved /
        // turned / flipped like the component, and the component's own designator / comment strings wherever they
        // are – from the library footprint kept with the component, else from a file component of that footprint
        let (ep_fp, own) = split_own_texts(&ep);
        if found.is_none() {
            if let Some(&di) = donors.of.get(&c.id) {
                let d = &donors.list[di];
                found = clone_xf(&d.comp, &d.parts, c, &ep_fp, orig.copper_count())
                    .map(|xf| (Tpl::Donor(di), xf, Some(own.clone())));
            }
        }
        if found.is_none() {
            for (ti, t) in orig.components().iter().enumerate() {
                if t.footprint != c.footprint
                    || t.kind != c.kind
                    || t.height != c.height
                    || t.user_parameters.is_some() != c.user_parameters.is_some()
                {
                    continue;
                }
                let (tp, _) = split_own_texts(&orig.component_parts(t.id));
                if let Some(xf) = clone_xf(t, &tp, c, &ep_fp, orig.copper_count()) {
                    found = Some((Tpl::File(ti), xf, Some(own.clone())));
                    break;
                }
            }
        }
        let Some((tpl, xf, own_texts)) = found else {
            return Err(err(format!(
                "added component {}: not a copy of a component of this file and not a footprint placed from a library or from this board (same primitives, moved / turned / flipped) – other added components are not saved yet",
                c.designator
            )));
        };
        if c.designator.is_empty() || c.designator.contains('|') || c.designator.starts_with('.') {
            return Err(err(
                "an added component's designator may not be empty, start with '.' or contain '|'",
            ));
        }
        st.add_comps.push(AddComp {
            id: c.id,
            tpl,
            xf,
            own_texts,
        });
        added_owner.insert(c.id);
    }
    for x in e.bodies().iter() {
        if orig.bodies().get(x.id).is_none()
            && !x.component.is_some_and(|c| added_owner.contains(&c))
        {
            return Err(err(
                "an added 3D body must belong to an added component copy",
            ));
        }
    }
    let of_added = |c: Option<tr_model::ComponentId>| c.is_some_and(|c| added_owner.contains(&c));
    // dimensions: the file's own stay as they are or are deleted (their records dropped – UX baseline gap 8e); ones
    // added in the editor (Place › Dimension › Linear) are appended after them
    {
        let (od, ed) = (orig.dimensions(), e.dimensions());
        let mut kept = std::collections::BTreeSet::new();
        let mut last: Option<u32> = None;
        let mut added_seen = false;
        for (k, d) in ed.iter().enumerate() {
            match e.dimension_source(k) {
                Some(src) => {
                    let o = (0..od.len()).find(|&j| orig.dimension_source(j) == Some(src));
                    let in_order = !added_seen && last.is_none_or(|l| l < src);
                    // a pure translation of a free (not associative) file dimension: its record is shifted
                    let moved = o.and_then(|j| {
                        (!orig.dimension_is_associative(j))
                            .then(|| dimension_translation(&od[j], d))
                            .flatten()
                    });
                    // a file dimension edited in Properties (QUEUE Q-024): its record differs from the file's;
                    // the graphics generated from the edited record (moved since, maybe) must be what the editor
                    // shows – then the edited record replaces the old one in place
                    let edited = o.and_then(|j| {
                        let rec = e.dimension_file_record(k)?;
                        if Some(rec) == orig.dimension_file_record(j) {
                            return None;
                        }
                        let g = crate::pcbdoc::dimension_lines(
                            &tr_model::sch::Props(rec.to_vec()),
                            &map.copper,
                            e,
                        )?;
                        let mut rec = rec.to_vec();
                        if &g != d {
                            shift_dimension_kv(&mut rec, dimension_translation(&g, d)?);
                        }
                        Some(rec)
                    });
                    match o {
                        Some(_) if edited.is_some() && in_order => {
                            kept.insert(src);
                            last = Some(src);
                            st.edit_dims
                                .insert(src as usize, (k, edited.expect("checked")));
                        }
                        Some(j) if &od[j] == d && in_order => {
                            kept.insert(src);
                            last = Some(src);
                        }
                        Some(_) if moved.is_some() && in_order => {
                            kept.insert(src);
                            last = Some(src);
                            st.move_dims.insert(src as usize, moved.expect("checked"));
                        }
                        _ => {
                            return Err(err(
                                "editing or reordering a dimension is not supported by the PcbDoc writer yet",
                            ))
                        }
                    }
                }
                None => {
                    let Some(rec) = e.dimension_record(k) else {
                        return Err(err("an added dimension has no file record"));
                    };
                    // moved after placement: the graphics of its record, shifted, must be what the editor shows
                    let gen = crate::pcbdoc::dimension_lines(
                        &tr_model::sch::Props(rec.to_vec()),
                        &map.copper,
                        e,
                    );
                    match gen {
                        Some(g) if &g == d => {}
                        Some(g) => match dimension_translation(&g, d) {
                            Some(sh) => {
                                st.add_dims_shift.insert(k, sh);
                            }
                            None => {
                                return Err(err(
                                    "editing an added dimension other than moving it is not supported by the PcbDoc writer yet",
                                ))
                            }
                        },
                        None => return Err(err("an added dimension's record makes no dimension")),
                    }
                    added_seen = true;
                    st.add_dims.push(k);
                }
            }
        }
        for j in 0..od.len() {
            match orig.dimension_source(j) {
                Some(src) if !kept.contains(&src) => {
                    st.del_dims.insert(src as usize);
                }
                Some(_) => {}
                None => {
                    // a board that was never read from a file: its dimensions have no record to drop
                    if j >= ed.len() || ed[j] != od[j] {
                        return Err(err(
                            "editing or deleting a dimension is not supported by the PcbDoc writer yet",
                        ));
                    }
                }
            }
        }
    }
    for t in e.tracks().iter() {
        if orig.tracks().get(t.id).is_none() {
            if of_added(t.component) {
                continue; // written with its component copy
            }
            if t.component.is_some() || (t.flags.polygon_fill && !pour_track_ok(t, e)?) {
                return Err(err(
                    "an added track may not belong to a component or a polygon",
                ));
            }
            st.add_tracks.push(t.id);
        }
    }
    for v in e.vias().iter() {
        if orig.vias().get(v.id).is_none() {
            if of_added(v.component) {
                continue; // written with its component copy
            }
            if v.component.is_some() {
                return Err(err(
                    "a via added to a component of the file is not saved yet",
                ));
            }
            st.add_vias.push(v.id);
        }
    }
    for a in e.arcs().iter() {
        if orig.arcs().get(a.id).is_none() {
            if of_added(a.component) {
                continue; // written with its component copy
            }
            if a.component.is_some() || a.flags.polygon_fill {
                return Err(err(
                    "an added arc may not belong to a component or a polygon",
                ));
            }
            st.add_arcs.push(a.id);
        }
    }
    for f in e.fills().iter() {
        if orig.fills().get(f.id).is_none() {
            if of_added(f.component) {
                continue; // written with its component copy
            }
            if f.component.is_some() || f.flags.polygon_fill {
                return Err(err(
                    "an added fill may not belong to a component or a polygon",
                ));
            }
            st.add_fills.push(f.id);
        }
    }
    for t in e.texts().iter() {
        if orig.texts().get(t.id).is_none() {
            if of_added(t.component) {
                continue; // written with its component copy
            }
            // QUEUE Q-131: a TrueType string is written too (an exploded dimension keeps its font)
            if t.component.is_some()
                || t.role != tr_model::TextRole::Free
                || matches!(t.font, tr_model::Font::Barcode { .. })
                || t.inverted.is_some()
                || t.barcode.is_some()
                || t.hidden
            {
                return Err(err(
                    "an added text must be a free stroke or TrueType string (no component, barcode or inverted text)",
                ));
            }
            if t.text.is_empty() || t.text.starts_with('.') || t.text.chars().count() > 255 {
                return Err(err(
                    "an added text may not be empty, a special string or longer than 255 characters",
                ));
            }
            st.add_texts.push(t.id);
        }
    }
    for p in e.pads().iter() {
        if orig.pads().get(p.id).is_none() {
            if of_added(p.component) {
                continue; // written with its component copy
            }
            if p.component.is_some() {
                return Err(err("an added pad may not belong to a component"));
            }
            st.add_pads.push(p.id);
        }
    }
    for p in orig.pads().iter() {
        if e.pads().get(p.id).is_none() {
            if p.component.is_some() {
                return Err(err("deleting a component's pad is not supported"));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(p.id).0) else {
                return Err(err("deleted pad has no source record"));
            };
            st.del_pads.insert(ix);
        }
    }
    let mut expect_del: Vec<tr_model::ObjectId> = Vec::new();
    for t in orig.tracks().iter() {
        if e.tracks().get(t.id).is_none() {
            // Q-121: the tracks of a hatched / outline-only pour leave when the pour is saved with new copper or is
            // deleted with them (part 3)
            if t.component.is_some() || (t.flags.polygon_fill && !pour_track_leaves(t, orig)) {
                return Err(err(
                    "deleting a component's track or a polygon fill track is not supported yet",
                ));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(t.id).0) else {
                return Err(err("deleted track has no source record"));
            };
            st.del_tracks.insert(ix);
            expect_del.push(t.id.into());
        }
    }
    for a in orig.arcs().iter() {
        if e.arcs().get(a.id).is_none() {
            if a.component.is_some() || a.flags.polygon_fill {
                return Err(err(
                    "deleting a component's arc or a polygon arc is not supported yet",
                ));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(a.id).0) else {
                return Err(err("deleted arc has no source record"));
            };
            st.del_arcs.insert(ix);
            expect_del.push(a.id.into());
        }
    }
    for v in orig.vias().iter() {
        if e.vias().get(v.id).is_none() {
            if v.component.is_some() {
                return Err(err(
                    "deleting a via of a component without the component is not supported yet",
                ));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(v.id).0) else {
                return Err(err("deleted via has no source record"));
            };
            st.del_vias.insert(ix);
            expect_del.push(v.id.into());
        }
    }
    for f in orig.fills().iter() {
        if e.fills().get(f.id).is_none() {
            if f.component.is_some() || f.flags.polygon_fill {
                return Err(err(
                    "deleting a component's fill or a polygon fill is not supported yet",
                ));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(f.id).0) else {
                return Err(err("deleted fill has no source record"));
            };
            st.del_fills.insert(ix);
            expect_del.push(f.id.into());
        }
    }
    // deleted polygon pours (UX baseline gap 8d): file index = position in `Polygons6` (= the reader's order)
    for (pi, p) in orig.polygons().iter().enumerate() {
        if e.polygons().get(p.id).is_none() {
            st.del_polys.insert(pi);
            expect_del.push(p.id.into());
        }
    }
    for t in orig.texts().iter() {
        if e.texts().get(t.id).is_none() {
            if t.component.is_some() {
                return Err(err(
                    "deleting a component's designator / comment text is not supported",
                ));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(t.id).0) else {
                return Err(err("deleted text has no source record"));
            };
            st.del_texts.insert(ix);
            expect_del.push(t.id.into());
        }
    }
    // free regions: solid copper, polygon pour cutouts, board cutouts (Q-053) and keep-out regions
    let free_region = |r: &tr_model::Region| r.component.is_none() && r.pad.is_none();
    for r in e.regions().iter() {
        if orig.regions().get(r.id).is_none() {
            if of_added(r.component) {
                continue; // written with its component copy
            }
            if !free_region(r) {
                return Err(err(
                    "an added region must be a free region (no component, no pad shape)",
                ));
            }
            if let Some(why) = region_save_refusal(&r.shape) {
                return Err(err(why));
            }
            st.add_free_regions.push(r.id);
        }
    }
    for r in orig.regions().iter() {
        if e.regions().get(r.id).is_none() {
            if !free_region(r) {
                return Err(err(
                    "deleting a component's region or a pad shape is not supported yet",
                ));
            }
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(r.id).0) else {
                return Err(err("deleted region has no source record"));
            };
            st.del_regions.insert(ix);
            expect_del.push(r.id.into());
        }
    }
    // a free region changed otherwise than by a plain move – its outline was reshaped (handles), its Kind, layer,
    // net or lock changed (Q-053): the old record is dropped and the region written anew at the end of both region
    // streams (the same two paths as delete + add, so every index list follows)
    let mut regions_replaced: std::collections::BTreeSet<tr_model::RegionId> = Default::default();
    for r in e.regions().iter() {
        let Some(o) = orig.regions().get(r.id) else {
            continue;
        };
        if o == r || !free_region(r) || !free_region(o) {
            continue;
        }
        let d = match (
            r.shape.outer.vertices.first(),
            o.shape.outer.vertices.first(),
        ) {
            (Some(a), Some(b)) => a.p - b.p,
            _ => tr_model::Point::ORIGIN,
        };
        let mut moved = o.clone();
        moved.shape = tr_model::Shape {
            outer: o.shape.outer.translated(d),
            holes: o.shape.holes.iter().map(|h| h.translated(d)).collect(),
        };
        if &moved == r {
            continue; // a plain move: the record's rings are shifted in place (below)
        }
        if let Some(why) = region_save_refusal(&r.shape) {
            return Err(err(why));
        }
        let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(r.id).0) else {
            return Err(err("changed region has no source record"));
        };
        st.del_regions.insert(ix);
        expect_del.push(r.id.into());
        st.add_free_regions.push(r.id);
        regions_replaced.insert(r.id);
    }
    let mut out: HashMap<(Rec, usize), Xf> = HashMap::new();
    let mut put = |id: tr_model::ObjectId, xf: Xf| -> crate::Result<()> {
        let Some(&(rec, ix)) = map.recs.get(&id.0) else {
            return Err(err(
                "changed object has no source record (not read from this file)",
            ));
        };
        out.insert((rec, ix), xf);
        Ok(())
    };
    let mut expect = BoardBuilder::from_board(orig.clone());
    // re-poured polygons (writer v2): only the fill may differ; solid copper pours only
    for p in e.polygons().iter() {
        let Some(o) = orig.polygons().get(p.id) else {
            // an added polygon pour (Place › Polygon Pour): a new Polygons6 record + its solid fill
            if !matches!(p.layer, tr_model::Layer::Copper(_)) {
                return Err(err("an added polygon pour must be on a copper layer"));
            }
            hatch_fill_as_tracks(p)?;
            // arc edges are written since Q-043 (`outline_series`); two arc vertices can already enclose an area
            if p.outline.len() < 2 || (p.outline.len() < 3 && !p.outline.has_arcs()) {
                return Err(err("an added polygon pour needs ≥ 3 outline vertices"));
            }
            if p.name.contains('|') || p.name.is_empty() {
                return Err(err("a polygon name may not be empty or contain '|'"));
            }
            for sh in p.fill.iter().flatten() {
                if sh.outer.has_arcs() || sh.holes.iter().any(|h| h.has_arcs()) {
                    return Err(err("a pour fill with arcs cannot be saved yet"));
                }
            }
            st.add_polys.push(p.id);
            continue;
        };
        let pi = orig
            .polygons()
            .iter()
            .position(|x| x.id == p.id)
            .expect("polygon of the file");
        if o == p {
            continue;
        }
        let mut o2 = o.clone();
        o2.fill = p.fill.clone();
        // writer v7 (Q-043): outline, net, layer, name and the settings the reader takes from the record may differ
        // too – the `Polygons6` record is patched key by key (`patch_polygon_records`)
        let edited_record = &o2 != p;
        if edited_record {
            o2.outline = p.outline.clone();
            o2.net = p.net;
            o2.layer = p.layer;
            o2.name = p.name.clone();
            let (a, b) = (&mut o2.settings, &p.settings);
            a.priority = b.priority;
            a.pour_over_same_net = b.pour_over_same_net;
            a.remove_dead_copper = b.remove_dead_copper;
            a.min_island_area = b.min_island_area;
            a.min_neck = b.min_neck;
            a.arc_tolerance = b.arc_tolerance;
            a.neck_from_rule = b.neck_from_rule;
            a.clear_same_net_pours = b.clear_same_net_pours;
            o2.flags.locked = p.flags.locked;
            o2.auto_name = p.auto_name;
            o2.ignore_violations = p.ignore_violations;
            if o.shelved != p.shelved {
                if p.shelved && (o.layer != p.layer || o.net != p.net) {
                    return Err(err(
                        "a polygon pour shelved together with a new layer or net cannot be saved yet – save the change first, then shelve it",
                    ));
                }
                o2.shelved = p.shelved;
            }
            a.outline_width = b.outline_width;
            // Q-121: the fill mode is HATCHSTYLE (+ TRACKWIDTH / GRIDSIZE of a lattice, N-051 measured)
            a.fill = b.fill;
            if &o2 != p {
                return Err(err(
                    "this change of a polygon pour cannot be saved yet (connect style, clearance override or flags)",
                ));
            }
            if p.outline.len() < 2 || (p.outline.len() < 3 && !p.outline.has_arcs()) {
                return Err(err("a polygon pour needs ≥ 3 outline vertices"));
            }
            if p.name.contains('|') || p.name.is_empty() {
                return Err(err("a polygon name may not be empty or contain '|'"));
            }
        }
        if !matches!(p.layer, tr_model::Layer::Copper(_)) {
            return Err(err(
                "only copper pours can be saved after a repour or an edit",
            ));
        }
        hatch_fill_as_tracks(p)?;
        for sh in p.fill.iter().flatten() {
            if sh.outer.has_arcs() || sh.holes.iter().any(|h| h.has_arcs()) {
                return Err(err("a pour fill with arcs cannot be saved yet"));
            }
        }
        let pi = u16::try_from(pi).map_err(|_| err("too many polygons"))?;
        // the fill records are rewritten when the copper, its net or its layer changed – a pour whose record
        // alone changed (name, flags, a setting not poured yet) keeps its fill records byte for byte.
        // Shelving keeps them too: RefEDA leaves the poured region of a shelved pour in the file (N-051, measured;
        // the reader gives a shelved pour no copper). Restoring rewrites them – the copper of the restored pour, or
        // none when it is not poured again, so no kept region comes back as its fill.
        let shelving = p.shelved && !o.shelved;
        let restoring = o.shelved && !p.shelved;
        if !shelving && (o.fill != p.fill || o.net != p.net || o.layer != p.layer || restoring) {
            st.fills.insert(pi, p.id);
        }
        if edited_record {
            st.mod_polys.insert(pi, p.id);
            if o.layer != p.layer {
                st.relayer_polys.insert(pi);
            }
        }
        if let Some(x) = expect.polygon_mut(p.id) {
            *x = p.clone();
        }
    }
    // text strings (writer v4, owner click-test #4 item 2): a component's designator / comment typed in Properties or
    // a free text's string – the record's string is replaced; the component's designator / comment / parameters
    // are expected as edited (the self-check re-reads them through the reader's rules)
    let mut text_comps: std::collections::BTreeSet<tr_model::ComponentId> = Default::default();
    for t in e.texts().iter() {
        let Some(o) = orig.texts().get(t.id) else {
            continue;
        };
        if o.text == t.text {
            continue;
        }
        if t.text.is_empty() || t.text.starts_with('.') || o.text.starts_with('.') {
            return Err(err(
                "a text string may not be empty or a special string (\".Designator\" …)",
            ));
        }
        if t.text.chars().count() > 255 {
            return Err(err("a text string is limited to 255 characters"));
        }
        let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(t.id).0) else {
            return Err(err("edited text has no source record"));
        };
        st.text_strings.insert(ix, t.text.clone());
        if let Some(x) = expect.text_mut(t.id) {
            x.text = t.text.clone();
        }
        if let Some(c) = t.component {
            text_comps.insert(c);
        }
    }
    for c in &text_comps {
        if let (Some(x), Some(n)) = (expect.component_mut(*c), e.component(*c)) {
            x.designator = n.designator.clone();
            x.comment = n.comment.clone();
            x.parameters = n.parameters.clone();
        }
    }
    // show designator / show comment: the byte-flagged designator / comment text of a component turned hidden or
    // visible → the component record's NAMEON / COMMENTON (the reader derives `hidden` from them)
    let (flags_before, flags_after) = (TextFlags::new(orig), TextFlags::new(e));
    for c in e.components().iter() {
        for (role, key) in [
            (tr_model::TextRole::Designator, "NAMEON"),
            (tr_model::TextRole::Comment, "COMMENTON"),
        ] {
            let (o, n) = (flags_before.of(c.id, role), flags_after.of(c.id, role));
            if o.len() != n.len() || o == n {
                continue;
            }
            let show = n.iter().all(|(_, h)| !h);
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(c.id).0) else {
                return Err(err("component without a source record"));
            };
            st.comp_flags.entry(ix).or_default().push((key, show));
            for (tid, h) in n {
                if let Some(t) = expect.text_mut(*tid) {
                    t.hidden = *h;
                }
            }
        }
    }
    for c in e.components().iter().take(n_oc) {
        let o0 = orig.components().get(c.id).expect("same ids");
        // locked / unlocked (Properties › Locked, R3): the component record's LOCKED key
        let mut o_l = o0.clone();
        if o0.locked != c.locked {
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(c.id).0) else {
                return Err(err("component without a source record"));
            };
            st.comp_flags
                .entry(ix)
                .or_default()
                .push(("LOCKED", c.locked));
            if let Some(x) = expect.component_mut(c.id) {
                x.locked = c.locked;
            }
            o_l.locked = c.locked;
        }
        let o = &o_l;
        let mut o_txt = o.clone();
        if text_comps.contains(&c.id) {
            o_txt.designator = c.designator.clone();
            o_txt.comment = c.comment.clone();
            o_txt.parameters = c.parameters.clone();
        }
        if o == c || &o_txt == c {
            continue;
        }
        // flipped to the other side (R3 `L`): mirror about the original reference point first
        let mirror = (c.side != o.side).then_some(o.position.x);
        if let Some(ax) = mirror {
            expect.flip_component(c.id, ax);
        }
        let o_rot = expect
            .board()
            .component(c.id)
            .map(|x| x.rotation)
            .unwrap_or(o.rotation);
        let theta = norm_deg(c.rotation - o_rot);
        if theta != 0.0 {
            expect.rotate_component(c.id, o.position, theta);
            // the file holds whole units: the rotated integers are rounded (as `Xf::raw` does on save)
            snap_component_to_file_grid(&mut expect, c.id);
        }
        let d = c.position - o.position;
        expect.translate(c.id, d);
        let xf = Xf {
            pivot: o.position,
            theta,
            d,
            mirror,
        };
        put(c.id.into(), xf)?;
        macro_rules! owned { ($($s:ident),*) => {$(
            for x in orig.$s().iter().filter(|x| x.component == Some(c.id)) { put(x.id.into(), xf)?; }
        )*}}
        owned!(pads, tracks, arcs, fills, regions, texts, bodies, vias);
    }
    macro_rules! free {
        ($store:ident, $anchor:expr) => {
            for x in e.$store().iter().filter(|x| x.component.is_none()) {
                let Some(o) = orig.$store().get(x.id) else {
                    continue;
                };
                if o != x {
                    let d = $anchor(x) - $anchor(o);
                    expect.translate(x.id, d);
                    put(x.id.into(), Xf::shift(d))?;
                }
            }
        };
    }
    // net of a pad (writer v6, QUEUE Q-044 Add / Remove Pin To / From Net of a component's pad; since Q-099 also a
    // free pad's net from its Properties): the record's net index is patched in place, whatever else changes with it
    for x in e.pads().iter() {
        let Some(o) = orig.pads().get(x.id) else {
            continue;
        };
        if o.net == x.net {
            continue;
        }
        let Some(&(rec, ix)) = map.recs.get(&tr_model::ObjectId::from(x.id).0) else {
            return Err(err("a pad whose net changed has no source record"));
        };
        st.props.entry((rec, ix)).or_default().net = Some(net_index(x.net, map)?);
        if let Some(p) = expect.pad_mut(x.id) {
            p.net = x.net;
        }
    }
    // schematic link of a component (writer v6, QUEUE Q-044 Update Component Link)
    for c in e.components().iter().take(n_oc) {
        let Some(o) = orig.components().get(c.id) else {
            continue;
        };
        if o.source == c.source {
            continue;
        }
        let (os, ns) = (
            o.source.clone().unwrap_or_default(),
            c.source.clone().unwrap_or_default(),
        );
        let mut keys: Vec<(&'static str, String)> = Vec::new();
        if os.unique_id != ns.unique_id {
            keys.push(("SOURCEUNIQUEID", ns.unique_id.clone()));
        }
        if os.hierarchical_path != ns.hierarchical_path {
            keys.push(("SOURCEHIERARCHICALPATH", ns.hierarchical_path.clone()));
        }
        // the other SOURCE… keys are read into the component's library / parameters as well: not saved alone
        let mut os2 = os.clone();
        (os2.unique_id, os2.hierarchical_path) =
            (ns.unique_id.clone(), ns.hierarchical_path.clone());
        if os2 != ns {
            return Err(err(
                "PcbDoc writer saves the schematic link of a component (unique id, hierarchical path) only – its library names, library reference and description are not saved yet",
            ));
        }
        let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(c.id).0) else {
            return Err(err("component without a source record"));
        };
        st.comp_keys.entry(ix).or_default().extend(keys);
        if let Some(x) = expect.component_mut(c.id) {
            x.source = c.source.clone();
        }
    }
    // a component's own parameter list (writer v8, QUEUE Q-054 phase 6: Change Component Parameters)
    for c in e.components().iter().take(n_oc) {
        let Some(o) = orig.components().get(c.id) else {
            continue;
        };
        if o.user_parameters == c.user_parameters {
            continue;
        }
        let (Some(_), Some(list)) = (&o.user_parameters, &c.user_parameters) else {
            return Err(err(format!(
                "component {}: the board file keeps no parameter list for it – a list cannot be added or removed",
                c.designator
            )));
        };
        crate::pcbwrite_params::check(&c.designator, list)?;
        let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(c.id).0) else {
            return Err(err("component without a source record"));
        };
        st.comp_params
            .insert(ix, (c.designator.clone(), list.clone()));
        if let Some(x) = expect.component_mut(c.id) {
            x.user_parameters = c.user_parameters.clone();
        }
    }
    // renamed nets (writer v6, QUEUE Q-044 Change Net Name): the `Nets6` record's NAME key
    for x in e.nets().iter() {
        let Some(o) = orig.nets().get(x.id) else {
            continue;
        };
        if o.name == x.name {
            continue;
        }
        let Some(ix) = map.nets.iter().position(|n| *n == x.id) else {
            return Err(err("renamed net has no source record"));
        };
        if e.nets().iter().any(|n| n.id != x.id && n.name == x.name) {
            return Err(err(format!("two nets would be named {}", x.name)));
        }
        st.net_names.insert(ix, x.name.clone());
        if let Some(n) = expect.net_mut(x.id) {
            n.name = x.name.clone();
        }
    }
    // Q-093: hidden connection lines (`VISIBLE`) and the line colour (`COLOR`) of a net of the file
    for x in e.nets().iter() {
        let Some(o) = orig.nets().get(x.id) else {
            continue;
        };
        let mut keys: Vec<(&'static str, Option<String>)> = Vec::new();
        if o.hide_connections != x.hide_connections {
            let v = if x.hide_connections { "FALSE" } else { "TRUE" };
            keys.push(("VISIBLE", Some(v.to_string())));
        }
        // Q-102: Edit Net › Remove Loops
        if o.keep_loops != x.keep_loops {
            let v = if x.keep_loops { "FALSE" } else { "TRUE" };
            keys.push(("LOOPREMOVAL", Some(v.to_string())));
        }
        // R-Q-123 (review S1-1): Edit Net › Connection Color › Default (`None`) on a net whose record carries a
        // COLOR removes the key, so the file reads back without a net colour (the system colour draws the lines).
        // ASSUMPTION: the reference tool reads a Nets6 record without COLOR with its default colour (UNVERIFIED –
        // no oracle lane; our reader and writer round-trip it)
        if o.color != x.color {
            keys.push(("COLOR", x.color.map(|c| c.to_string())));
        }
        if keys.is_empty() {
            continue;
        }
        let Some(ix) = map.nets.iter().position(|n| *n == x.id) else {
            return Err(err("changed net has no source record"));
        };
        st.net_keys.insert(ix, keys);
        if let Some(n) = expect.net_mut(x.id) {
            n.hide_connections = x.hide_connections;
            n.keep_loops = x.keep_loops;
            n.color = x.color;
        }
    }
    // renamed free pads (footprint editor Properties): name block replaced
    for x in e.pads().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.pads().get(x.id) else {
            continue;
        };
        if o.name != x.name {
            let Some(&(_, ix)) = map.recs.get(&tr_model::ObjectId::from(x.id).0) else {
                return Err(err("renamed pad has no source record"));
            };
            st.pad_names.insert(ix, x.name.clone());
            if let Some(p) = expect.pad_mut(x.id) {
                p.name = x.name.clone();
            }
        }
    }
    // property edits (writer v3, PCB Properties panel): width / layer / net of free tracks, width / radius / layer /
    // net of free arcs, diameter / hole / net of vias – patched in place, record offsets as read by the reader
    let layer_byte = |l: tr_model::Layer| {
        crate::pcbdoc::layer_id(l, &map.copper)
            .ok_or_else(|| err(format!("layer {l:?} cannot be written")))
    };
    let rec_of = |id: tr_model::ObjectId| -> crate::Result<(Rec, usize)> {
        map.recs
            .get(&id.0)
            .copied()
            .ok_or_else(|| err("changed object has no source record"))
    };
    for x in e.tracks().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.tracks().get(x.id) else {
            continue;
        };
        if (o.width, o.layer, o.net) == (x.width, x.layer, x.net) {
            continue;
        }
        let mut pp = PropPatch::default();
        if o.width != x.width {
            pp.i32s.push((29, to_refeda(x.width)));
        }
        if o.layer != x.layer {
            pp.layer = Some(layer_byte(x.layer)?);
        }
        if o.net != x.net {
            pp.net = Some(net_index(x.net, map)?);
        }
        st.props.insert(rec_of(x.id.into())?, pp);
        if let Some(t) = expect.track_mut(x.id) {
            (t.width, t.layer, t.net) = (x.width, x.layer, x.net);
        }
    }
    for x in e.arcs().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.arcs().get(x.id) else {
            continue;
        };
        if (o.width, o.radius, o.layer, o.net) == (x.width, x.radius, x.layer, x.net) {
            continue;
        }
        let mut pp = PropPatch::default();
        if o.radius != x.radius {
            pp.i32s.push((21, to_refeda(x.radius)));
        }
        if o.width != x.width {
            pp.i32s.push((41, to_refeda(x.width)));
        }
        if o.layer != x.layer {
            pp.layer = Some(layer_byte(x.layer)?);
        }
        if o.net != x.net {
            pp.net = Some(net_index(x.net, map)?);
        }
        st.props.insert(rec_of(x.id.into())?, pp);
        if let Some(a) = expect.arc_mut(x.id) {
            (a.width, a.radius, a.layer, a.net) = (x.width, x.radius, x.layer, x.net);
        }
    }
    for x in e.vias().iter() {
        let Some(o) = orig.vias().get(x.id) else {
            continue;
        };
        if (o.diameter, o.hole, o.net) == (x.diameter, x.hole, x.net) {
            continue;
        }
        let mut pp = PropPatch::default();
        if o.diameter != x.diameter {
            pp.i32s.push((21, to_refeda(x.diameter)));
        }
        if o.hole != x.hole {
            pp.i32s.push((25, to_refeda(x.hole)));
        }
        if o.net != x.net {
            pp.net = Some(net_index(x.net, map)?);
        }
        st.props.insert(rec_of(x.id.into())?, pp);
        if let Some(v) = expect.via_mut(x.id) {
            (v.diameter, v.hole, v.net) = (x.diameter, x.hole, x.net);
        }
    }
    // locked / unlocked free tracks, arcs, vias and fills (Properties › Locked, R3): head flag bit patched in place
    macro_rules! lock {
        ($store:ident, $m:ident, $free:expr) => {
            for x in e.$store().iter().filter($free) {
                let Some(o) = orig.$store().get(x.id) else {
                    continue;
                };
                if o.flags.locked != x.flags.locked {
                    st.props.entry(rec_of(x.id.into())?).or_default().locked = Some(x.flags.locked);
                    if let Some(y) = expect.$m(x.id) {
                        y.flags.locked = x.flags.locked;
                    }
                }
            }
        };
    }
    lock!(tracks, track_mut, |x: &&tr_model::Track| x
        .component
        .is_none());
    lock!(arcs, arc_mut, |x: &&tr_model::Arc| x.component.is_none());
    lock!(vias, via_mut, |_: &&tr_model::Via| true);
    lock!(fills, fill_mut, |x: &&tr_model::Fill| x.component.is_none());
    lock!(pads, pad_mut, |x: &&tr_model::Pad| x.component.is_none());
    free!(pads, |p: &tr_model::Pad| p.position);
    free!(tracks, |t: &tr_model::Track| t.start);
    free!(arcs, |a: &tr_model::Arc| a.center);
    // free fills (UX baseline gap 8b slice 2 – Properties › Corner 1 / 2 X / Y, Rotation, Layer, Net – and moves): the
    // corners and the rotation are written as absolute values (a resize is no transform), layer byte + V7 code and net
    // patched in place
    for x in e.fills().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.fills().get(x.id) else {
            continue;
        };
        let mut o2 = o.clone();
        o2.flags.locked = x.flags.locked;
        if &o2 == x {
            continue;
        }
        let layer = if o.layer != x.layer {
            Some(layer_byte(x.layer)?)
        } else {
            None
        };
        let net = if o.net != x.net {
            Some(net_index(x.net, map)?)
        } else {
            None
        };
        let pp = st.props.entry(rec_of(x.id.into())?).or_default();
        if (o.corner1, o.corner2) != (x.corner1, x.corner2) {
            for (off, v) in [
                (13, x.corner1.x),
                (17, x.corner1.y),
                (21, x.corner2.x),
                (25, x.corner2.y),
            ] {
                pp.i32s.push((off, to_refeda(v)));
            }
        }
        if o.rotation != x.rotation {
            pp.f64s.push((29, x.rotation));
        }
        if layer.is_some() {
            pp.layer = layer;
        }
        if net.is_some() {
            pp.net = net;
        }
        if let Some(y) = expect.fill_mut(x.id) {
            (y.corner1, y.corner2, y.rotation, y.layer, y.net) =
                (x.corner1, x.corner2, x.rotation, x.layer, x.net);
        }
    }
    // free regions: a plain move shifts the record's rings (a replaced one is written anew, see above)
    for x in e.regions().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.regions().get(x.id) else {
            continue;
        };
        if o != x && !regions_replaced.contains(&x.id) {
            let anchor = |r: &tr_model::Region| {
                r.shape
                    .outer
                    .vertices
                    .first()
                    .map(|v| v.p)
                    .unwrap_or_default()
            };
            let d = anchor(x) - anchor(o);
            expect.translate(x.id, d);
            put(x.id.into(), Xf::shift(d))?;
        }
    }
    for x in e.texts().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.texts().get(x.id) else {
            continue;
        };
        let mut o2 = o.clone();
        o2.text = x.text.clone();
        if &o2 == x {
            continue;
        }
        // UX baseline gap 8c slice 2 (Properties › String): height, stroke width, rotation, mirror and layer are
        // patched in place (record offsets as read by the reader), the position is a shift
        let d = x.position - o.position;
        if d != tr_model::Point::ORIGIN {
            expect.translate(x.id, d);
            put(x.id.into(), Xf::shift(d))?;
        }
        if (o.height, o.stroke_width, o.rotation, o.mirrored, o.layer)
            != (x.height, x.stroke_width, x.rotation, x.mirrored, x.layer)
        {
            let layer = if o.layer != x.layer {
                Some(layer_byte(x.layer)?)
            } else {
                None
            };
            let pp = st.props.entry(rec_of(x.id.into())?).or_default();
            if o.height != x.height {
                pp.i32s.push((21, to_refeda(x.height)));
            }
            if o.stroke_width != x.stroke_width {
                pp.i32s.push((36, to_refeda(x.stroke_width)));
            }
            if o.rotation != x.rotation {
                pp.f64s.push((27, x.rotation));
            }
            if o.mirrored != x.mirrored {
                pp.u8s.push((35, u8::from(x.mirrored)));
            }
            if layer.is_some() {
                pp.layer = layer;
            }
            if let Some(y) = expect.text_mut(x.id) {
                (y.height, y.stroke_width, y.rotation, y.mirrored, y.layer) =
                    (x.height, x.stroke_width, x.rotation, x.mirrored, x.layer);
            }
        }
    }
    // free vias (a via of a component moved with it above)
    for x in e.vias().iter().filter(|x| x.component.is_none()) {
        let Some(o) = orig.vias().get(x.id) else {
            continue;
        };
        if o != x {
            let d = x.position - o.position;
            expect.translate(x.id, d);
            put(x.id.into(), Xf::shift(d))?;
        }
    }
    for id in expect_del {
        expect.remove(id);
    }
    for p in orig.pads().iter() {
        if e.pads().get(p.id).is_none() {
            expect.remove(p.id);
        }
    }
    for j in (0..orig.dimensions().len()).rev() {
        let src = orig.dimension_source(j).map(|s| s as usize);
        if let Some(d) = src.and_then(|s| st.move_dims.get(&s)) {
            expect.translate_dimension(j, *d);
        }
        if let Some((k, rec)) = src.and_then(|s| st.edit_dims.get(&s)) {
            expect.replace_dimension(j, e.dimensions()[*k].clone(), rec.clone());
        }
        if src.is_some_and(|s| st.del_dims.contains(&s)) {
            expect.remove_dimension(j);
        }
    }
    for k in &st.add_dims {
        let rec = e.dimension_record(*k).expect("checked above").to_vec();
        expect.add_dimension(e.dimensions()[*k].clone(), rec);
    }
    let mut e_old = BoardBuilder::from_board(e.clone());
    for id in &st.add_tracks {
        e_old.remove(*id);
    }
    for id in &st.add_vias {
        e_old.remove(*id);
    }
    for id in &st.add_arcs {
        e_old.remove(*id);
    }
    for id in &st.add_fills {
        e_old.remove(*id);
    }
    for id in &st.add_free_regions {
        e_old.remove(*id);
    }
    for id in &st.add_polys {
        e_old.remove(*id);
    }
    for id in &st.add_texts {
        e_old.remove(*id);
    }
    for id in &st.add_pads {
        e_old.remove(*id);
    }
    for a in &st.add_comps {
        let parts = e.component_parts(a.id);
        let ids: Vec<tr_model::ObjectId> = parts
            .pads
            .iter()
            .map(|x| x.id.into())
            .chain(parts.tracks.iter().map(|x| x.id.into()))
            .chain(parts.arcs.iter().map(|x| x.id.into()))
            .chain(parts.fills.iter().map(|x| x.id.into()))
            .chain(parts.regions.iter().map(|x| x.id.into()))
            .chain(parts.texts.iter().map(|x| x.id.into()))
            .chain(parts.bodies.iter().map(|x| x.id.into()))
            .chain(parts.vias.iter().map(|x| x.id.into()))
            .collect();
        for id in ids {
            e_old.remove(id);
        }
        e_old.remove(a.id);
    }
    // edited rules (Rules6 is patched from the records): what the reader bakes into primitives from the mask rules –
    // the tenting of "from rule" vias, the closed opening of tented "from rule" pads – is expected as the edited
    // rules give it; the self-check re-reads the written file and compares it with the edited board
    let rules_of = |b: &Board| -> Vec<(u64, Vec<(String, String)>)> {
        b.rules().iter().map(|r| (r.id.0, r.raw.clone())).collect()
    };
    if rules_of(orig) != rules_of(e) {
        expect.copy_rules_from(e);
        expect.refresh_rule_tenting();
    }
    masks::plan_masks(&mut expect, e, map, &mut st.props)?;
    if let Some(diff) = board_difference(&expect.build(), &e_old.build()) {
        return Err(err(format!(
            "PcbDoc writer saves component moves / rotations / flips, primitive moves, added / deleted tracks, arcs and vias, free track / arc width, layer, net and via size, net only – other change: {}",
            diff.chars().take(300).collect::<String>()
        )));
    }
    Ok((out, st))
}

/// A Texts6 record (`type u8 | u32 len | geometry | u32 len | u8 n + n Latin-1 bytes [+ rest]`) with a new string;
/// characters beyond Latin-1 are written as '?' there (the `WideStrings6` entry carries the real text).
fn with_text_string(r: &[u8], text: &str) -> crate::Result<Vec<u8>> {
    let g_len = u32_at(r, 1)?;
    let s_at = 5 + g_len;
    let s_len = u32_at(r, s_at)?;
    let blk = r
        .get(s_at + 4..s_at + 4 + s_len)
        .ok_or_else(|| err("text record too short"))?;
    let old_n = blk.first().copied().unwrap_or(0) as usize;
    let rest = blk.get(1 + old_n..).unwrap_or_default();
    let bytes: Vec<u8> = text
        .chars()
        .map(|c| {
            if (c as u32) < 256 {
                c as u32 as u8
            } else {
                b'?'
            }
        })
        .collect();
    let n = u8::try_from(bytes.len()).map_err(|_| err("text longer than 255 characters"))?;
    let mut out = r[..s_at].to_vec();
    out.extend(((1 + bytes.len() + rest.len()) as u32).to_le_bytes());
    out.push(n);
    out.extend(&bytes);
    out.extend(rest);
    out.extend(r.get(s_at + 4 + s_len..).unwrap_or_default());
    Ok(out)
}

/// `WideStrings6/Data` (`u32 index | u32 byte length | UTF-16LE + NUL`; empty = length 2, no payload) with the
/// entries in `new` replaced (the replaced indices are added to `done`).
fn with_wide_strings(
    data: &[u8],
    new: &HashMap<u32, String>,
    done: &mut std::collections::HashSet<u32>,
) -> crate::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + 64);
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let ix = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let n = u32_at(data, i + 4)?;
        let payload = if n == 2 { 0 } else { n };
        let end = (i + 8 + payload).min(data.len());
        match new.get(&ix) {
            Some(t) => {
                let mut units: Vec<u16> = t.encode_utf16().collect();
                units.push(0);
                out.extend(ix.to_le_bytes());
                out.extend(((units.len() * 2) as u32).to_le_bytes());
                for u in units {
                    out.extend(u.to_le_bytes());
                }
                done.insert(ix);
            }
            None => out.extend_from_slice(&data[i..end]),
        }
        i = end;
    }
    out.extend_from_slice(&data[i.min(data.len())..]);
    Ok(out)
}

/// Snap every coordinate of component `c` and the primitives it owns to the PcbDoc resolution (0.0001 mil): a rotation
/// by an angle that is not a multiple of 90° puts points between file units, which the file cannot hold – the PcbDoc
/// writer rotates the file's own integers the same way and rounds them like this, so the saved board reads back equal.
pub fn snap_component_to_file_grid(b: &mut BoardBuilder, c: tr_model::ComponentId) {
    let g = |p: Point| Point::new(from_refeda(to_refeda(p.x)), from_refeda(to_refeda(p.y)));
    let gc = |k: &mut tr_model::shape::Contour| {
        for v in &mut k.vertices {
            v.p = g(v.p);
            if let Some(a) = v.arc.as_mut() {
                a.center = g(a.center);
            }
        }
    };
    let board = b.board().clone();
    if let Some(x) = b.component_mut(c) {
        x.position = g(x.position);
    }
    for o in board.pads().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.pad_mut(o.id) {
            x.position = g(x.position);
        }
    }
    for o in board.tracks().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.track_mut(o.id) {
            (x.start, x.end) = (g(x.start), g(x.end));
        }
    }
    for o in board.arcs().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.arc_mut(o.id) {
            x.center = g(x.center);
        }
    }
    for o in board.fills().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.fill_mut(o.id) {
            (x.corner1, x.corner2) = (g(x.corner1), g(x.corner2));
        }
    }
    for o in board.regions().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.region_mut(o.id) {
            gc(&mut x.shape.outer);
            for h in &mut x.shape.holes {
                gc(h);
            }
        }
    }
    for o in board.texts().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.text_mut(o.id) {
            x.position = g(x.position);
        }
    }
    for o in board.bodies().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.body_mut(o.id) {
            x.position = g(x.position);
            gc(&mut x.outline);
        }
    }
    for o in board.vias().iter().filter(|o| o.component == Some(c)) {
        if let Some(x) = b.via_mut(o.id) {
            x.position = g(x.position);
        }
    }
}

fn set_i32(b: &mut [u8], o: usize, v: i64) -> crate::Result<()> {
    let s = b.get_mut(o..o + 4).ok_or_else(|| err("record too short"))?;
    let x: i32 = v
        .try_into()
        .map_err(|_| err("coordinate out of the file's range"))?;
    s.copy_from_slice(&x.to_le_bytes());
    Ok(())
}
fn get_i32(b: &[u8], o: usize) -> crate::Result<i64> {
    b.get(o..o + 4)
        .map(|x| i32::from_le_bytes([x[0], x[1], x[2], x[3]]) as i64)
        .ok_or_else(|| err("record too short"))
}
fn get_f64(b: &[u8], o: usize) -> crate::Result<f64> {
    b.get(o..o + 8)
        .map(|x| f64::from_le_bytes(x.try_into().unwrap()))
        .ok_or_else(|| err("record too short"))
}
fn set_f64(b: &mut [u8], o: usize, v: f64) -> crate::Result<()> {
    let s = b.get_mut(o..o + 8).ok_or_else(|| err("record too short"))?;
    s.copy_from_slice(&v.to_le_bytes());
    Ok(())
}
/// i32 point at `o` / `o + 4` through the transform.
fn xf_i32(b: &mut [u8], o: usize, xf: &Xf) -> crate::Result<()> {
    let (x, y) = xf.raw(get_i32(b, o)?, get_i32(b, o + 4)?);
    set_i32(b, o, x)?;
    set_i32(b, o + 4, y)
}
/// f64 angle at `o` through the transform.
fn xf_angle(b: &mut [u8], o: usize, xf: &Xf) -> crate::Result<()> {
    if xf.turns() {
        let a = get_f64(b, o)?;
        set_f64(b, o, xf.a(a))?;
    }
    Ok(())
}
fn u32_at(b: &[u8], o: usize) -> crate::Result<usize> {
    b.get(o..o + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
        .ok_or_else(|| err("record too short"))
}

/// "1234.5678mil" with at most 4 decimals (the file's own format).
pub(crate) fn mil_text(c: Coord) -> String {
    let u = to_refeda(c); // 1e-4 mil
    let neg = u < 0;
    let a = u.unsigned_abs();
    let (i, f) = (a / 10_000, a % 10_000);
    let mut s = if f == 0 {
        format!("{i}")
    } else {
        let mut fs = format!("{f:04}");
        while fs.ends_with('0') {
            fs.pop();
        }
        format!("{i}.{fs}")
    };
    if neg {
        s.insert(0, '-');
    }
    s.push_str("mil");
    s
}

/// Component ROTATION text: " 9.00000000000000E+0001" (sign or space, 15 significant digits, 4-digit exponent).
pub(crate) fn rot_text(a: f64) -> String {
    let sign = if a < 0.0 { '-' } else { ' ' };
    let v = a.abs();
    if v == 0.0 {
        return format!("{sign}0.00000000000000E+0000");
    }
    let s = format!("{v:.14E}"); // e.g. "9.00000000000000E1"
    let (m, e) = s.split_once('E').unwrap();
    let e: i32 = e.parse().unwrap();
    format!("{sign}{m}E{}{:04}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// Replace the value of `|KEY=` in a |K=V| text, keeping every other byte.
fn set_key(text: &mut Vec<u8>, key: &str, f: impl Fn(&str) -> String) -> crate::Result<()> {
    let pat = format!("|{key}=");
    // the first key of a property list may stand without the leading bar (Q-148: 3D bodies of library footprints
    // start with `V7_LAYER=…`; a flip of such a part was refused with "key V7_LAYER not found")
    let vs = if text.starts_with(&pat.as_bytes()[1..]) {
        pat.len() - 1
    } else {
        text.windows(pat.len())
            .position(|w| w == pat.as_bytes())
            .ok_or_else(|| err(format!("key {key} not found")))?
            + pat.len()
    };
    let ve = text[vs..]
        .iter()
        .position(|&b| b == b'|' || b == 0 || b == b'\r' || b == b'\n')
        .map(|n| vs + n)
        .unwrap_or(text.len());
    let old = String::from_utf8_lossy(&text[vs..ve]).to_string();
    let new = f(&old);
    text.splice(vs..ve, new.into_bytes());
    Ok(())
}
/// `PADINDEX` (1-based `Pads6` record of the pad a custom-shape region belongs to) of a framed region record.
fn set_region_pad_index(r: &mut Vec<u8>, index: usize) -> crate::Result<()> {
    let pl = u32_at(r, 5 + 18)?;
    let ps = 5 + 22;
    let mut props = r
        .get(ps..ps + pl)
        .ok_or_else(|| err("props run past the record"))?
        .to_vec();
    set_key(&mut props, "PADINDEX", |_| index.to_string())?;
    r[5 + 18..ps].copy_from_slice(&(props.len() as u32).to_le_bytes());
    r.splice(ps..ps + pl, props);
    refresh_len(r, Framing::Bin);
    Ok(())
}

/// Set `|key=value` in a text record body, appending it before the closing NUL when the key is missing.
pub(crate) fn set_or_add_key(text: &mut Vec<u8>, key: &str, value: &str) {
    if set_key(text, key, |_| value.to_string()).is_ok() {
        return;
    }
    let at = text
        .iter()
        .rposition(|&b| b != 0)
        .map(|i| i + 1)
        .unwrap_or(text.len());
    let add = format!("|{key}={value}");
    text.splice(at..at, add.into_bytes());
}

fn len_of(s: &str) -> Coord {
    crate::pcbdoc::length(s)
}
fn num_of(s: &str) -> f64 {
    s.trim().parse().unwrap_or(0.0)
}

fn frames(data: &[u8], kind: Framing) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let len = |i: usize| -> Option<usize> {
        data.get(i..i + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
    };
    while i < data.len() {
        let s = i;
        match kind {
            Framing::Text => {
                let Some(n) = len(i) else { break };
                i = (i + 4 + n).min(data.len());
            }
            Framing::Bin => {
                let Some(n) = len(i + 1) else { break };
                i = (i + 5 + n).min(data.len());
            }
            Framing::Blocks(k) => {
                i += 1;
                for _ in 0..k {
                    let Some(n) = len(i) else { break };
                    i = (i + 4 + n).min(data.len());
                }
            }
        }
        out.push((s, i));
    }
    out
}

#[derive(Clone, Copy)]
enum Framing {
    Text,
    Bin,
    Blocks(usize),
}

/// Fix the u32 length of a framed record after its body changed.
fn refresh_len(r: &mut [u8], kind: Framing) {
    match kind {
        Framing::Text => {
            let n = (r.len() - 4) as u32;
            r[0..4].copy_from_slice(&n.to_le_bytes());
        }
        Framing::Bin => {
            let n = (r.len() - 5) as u32;
            r[1..5].copy_from_slice(&n.to_le_bytes());
        }
        Framing::Blocks(_) => {}
    }
}

/// Patch the vertex lists of a Regions6 / ComponentBodies6 record body (plain f64 rings).
/// Plain f64 rings (Regions6 / ComponentBodies6 vertex lists) through the transform.
fn xf_plain_rings(body: &mut [u8], from: usize, xf: &Xf) -> crate::Result<()> {
    let mut o = from;
    while o + 4 <= body.len() {
        let n = u32_at(body, o)?;
        o += 4;
        if o + n * 16 > body.len() {
            return Err(err("region ring runs past its record"));
        }
        for k in 0..n {
            let v = o + k * 16;
            let (x, y) = xf.raw(
                get_f64(body, v)?.round() as i64,
                get_f64(body, v + 8)?.round() as i64,
            );
            set_f64(body, v, x as f64)?;
            set_f64(body, v + 8, y as f64)?;
        }
        o += n * 16;
    }
    Ok(())
}

/// Shape-based record body: outer ring of 37-byte vertices (arc vertices: centre + angles turn too), holes plain.
/// `body`: the closing vertex of a 3D body turns only its x / y (Item 6i: centre and angles stay as in the library).
fn xf_shape_rings(body: &mut [u8], from: usize, xf: &Xf, is_body: bool) -> crate::Result<()> {
    let n = u32_at(body, from)? + 1;
    let mut o = from + 4;
    if o + n * 37 > body.len() {
        return Err(err("shape-based ring runs past its record"));
    }
    for k in 0..n {
        let v = o + k * 37;
        let is_arc = body[v] != 0 && !(is_body && k + 1 == n);
        xf_i32(body, v + 1, xf)?;
        if is_arc {
            xf_i32(body, v + 9, xf)?;
            // radius i32 at 17 (unchanged), start / end f64 at 21 / 29 (corpus, Q-109)
            if xf.turns() {
                let (s0, e0) = (get_f64(body, v + 21)?, get_f64(body, v + 29)?);
                let (s1, e1) = xf.arc(s0, e0);
                set_f64(body, v + 21, s1)?;
                set_f64(body, v + 29, e1)?;
            }
        }
    }
    o += n * 37;
    xf_plain_rings(body, o, xf)
}

/// Region / body record (`type | len | head 18 | u32 pl | props | rings`): props keys + rings, both lengths fixed.
fn xf_record_with_props(
    r: &mut Vec<u8>,
    xf: &Xf,
    body_props: bool,
    shape_based: bool,
    layer: (u8, u8),
) -> crate::Result<()> {
    let pl = u32_at(r, 5 + 18)?;
    let ps = 5 + 22;
    let mut props = r
        .get(ps..ps + pl)
        .ok_or_else(|| err("props run past the record"))?
        .to_vec();
    let (mut extruded, mut extruded_keep) = (false, false);
    if body_props {
        let text = String::from_utf8_lossy(&props).to_string();
        let grab = |k: &str| {
            text.split('|')
                .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
                .unwrap_or_default()
        };
        let p = xf.p(Point::new(
            len_of(&grab("MODEL.2D.X")),
            len_of(&grab("MODEL.2D.Y")),
        ));
        set_key(&mut props, "MODEL.2D.X", |_| mil_text(p.x))?;
        set_key(&mut props, "MODEL.2D.Y", |_| mil_text(p.y))?;
        if xf.turns() {
            // tr-model `ComponentBody::extruded_origin`: a body without an outline turns as before (ROTZ)
            let ring = u32_at(r, ps + pl).unwrap_or(0) > 0;
            match grab("MODEL.MODELTYPE").trim() {
                "1" => set_key(&mut props, "MODEL.3D.ROTZ", |v| {
                    format!("{:.3}", xf.a_body(num_of(v)))
                })?,
                _ if !ring => set_key(&mut props, "MODEL.3D.ROTZ", |v| {
                    format!("{:.3}", xf.a_body(num_of(v)))
                })?,
                // extruded (RefEDA session Item 6i, Q-319): ROTZ stays, the turn lives in the vertices; a new
                // MODELID / CHECKSUM per turned shape (identical shapes keep sharing one), from the old id and the
                // turn so both body streams get the same text; the box centre and BODYPROJECTION follow the rings
                "0" => {
                    let mut seed = grab("MODELID").into_bytes();
                    seed.extend(format!("|{}|{}", xf.theta, xf.mirror.is_some()).into_bytes());
                    let (guid, sum) = crate::pcblib::shape_id(&seed);
                    set_key(&mut props, "MODELID", |_| guid.clone())?;
                    set_key(&mut props, "MODEL.CHECKSUM", |_| sum.to_string())?;
                    extruded = true;
                }
                // the other non-STEP kinds (2 = cylinder, 3 = sphere) are extruded bodies in tr-model too: only the
                // box centre of the turned outline it holds; ROTZ, id and BODYPROJECTION unchanged (UNVERIFIED)
                _ => extruded_keep = true,
            }
        }
    }
    // flipped: V7_LAYER follows the layer byte when it names the old layer
    if layer.0 != layer.1 {
        if let (Some(o), Some(n)) = (v7_name(layer.0), v7_name(layer.1)) {
            let text = String::from_utf8_lossy(&props).to_string();
            if text.split('|').any(|kv| kv == format!("V7_LAYER={o}")) {
                set_key(&mut props, "V7_LAYER", |_| n.clone())?;
            }
        }
    }
    let mut body: Vec<u8> = r[5..ps].to_vec();
    body[18..22].copy_from_slice(&(props.len() as u32).to_le_bytes());
    let rings_from = body.len() + props.len();
    body.extend_from_slice(&props);
    body.extend_from_slice(&r[ps + pl..]);
    if shape_based {
        xf_shape_rings(&mut body, rings_from, xf, body_props)?;
    } else {
        xf_plain_rings(&mut body, rings_from, xf)?;
    }
    r.truncate(5);
    r.extend_from_slice(&body);
    refresh_len(r, Framing::Bin);
    if extruded || extruded_keep {
        finish_extruded_body(r, shape_based, extruded && xf.mirror.is_some(), false)?;
    }
    Ok(())
}

/// RefEDA's extended ("V7") layer code of a legacy layer byte – stored next to the byte in most binary primitive
/// records (corpus, every record: Tracks6 body 41, Arcs6 52, Fills6 42, Texts6 geometry 226, Pads6 geometry 114) and
/// as `V7_LAYER=<name>` in region / body properties. RefEDA takes the layer from it (oracle R20261102T1725: an arc
/// written with only the byte changed opened on its template's mechanical layer). `None` = not known here.
pub(crate) fn v7_code(l: u8) -> Option<u32> {
    Some(match l {
        1 => 0x0100_0001,
        2..=31 => 0x0100_0000 | l as u32,
        32 => 0x0100_FFFF,
        33..=38 => 0x0103_0006 + (l as u32 - 33),
        56 => 0x0103_000D,
        57..=72 => 0x0102_0000 | (l as u32 - 56),
        74 => 0x0103_000F,
        _ => return None,
    })
}

/// `V7_LAYER` property name of a legacy layer byte (regions / component bodies).
fn v7_name(l: u8) -> Option<String> {
    Some(match l {
        1 => "TOP".into(),
        32 => "BOTTOM".into(),
        33 => "TOPOVERLAY".into(),
        34 => "BOTTOMOVERLAY".into(),
        35 => "TOPPASTE".into(),
        36 => "BOTTOMPASTE".into(),
        37 => "TOPSOLDER".into(),
        38 => "BOTTOMSOLDER".into(),
        56 => "KEEPOUT".into(),
        57..=72 => format!("MECHANICAL{}", l - 56),
        74 => "MULTILAYER".into(),
        _ => return None,
    })
}

/// Body offset of the V7 layer code in a binary record of `rec` (None: no such field / not a fixed offset).
fn v7_offset(rec: Rec) -> Option<usize> {
    match rec {
        Rec::Tracks => Some(41),
        Rec::Arcs => Some(52),
        Rec::Fills => Some(42),
        Rec::Texts => Some(226),
        _ => None,
    }
}

/// Replace the V7 layer code at `at` (absolute record index) when it is the code of `old` (records without the field or
/// with a code that does not belong to `old` – e.g. a mechanical layer beyond 16 – are left alone).
fn set_v7(r: &mut [u8], at: usize, old: u8, new: u8) {
    let (Some(o), Some(n)) = (v7_code(old), v7_code(new)) else {
        return;
    };
    if let Some(b) = r.get_mut(at..at + 4) {
        if u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == o {
            b.copy_from_slice(&n.to_le_bytes());
        }
    }
}

/// A NEW record's V7 layer code: written when the (template) record has a V7-looking field there (high byte 1).
fn set_v7_new(r: &mut [u8], at: usize, layer: u8) {
    if let (Some(c), Some(b)) = (v7_code(layer), r.get_mut(at..at + 4)) {
        if b[3] == 0x01 {
            b.copy_from_slice(&c.to_le_bytes());
        }
    }
}

/// Flip a record's head layer byte (bin records: body byte 0 = record byte 5) to the opposite side and the V7 layer
/// code at body offset `v7` (relative to `at`); returns (old, new).
fn flip_head_layer_v7(
    r: &mut [u8],
    at: usize,
    v7: Option<usize>,
    xf: &Xf,
    lf: &dyn Fn(u8) -> crate::Result<u8>,
) -> crate::Result<(u8, u8)> {
    let l = *r.get(at).ok_or_else(|| err("record too short"))?;
    if xf.mirror.is_none() {
        return Ok((l, l));
    }
    let n = lf(l)?;
    r[at] = n;
    if let Some(o) = v7 {
        set_v7(r, at + o, l, n);
    }
    Ok((l, n))
}

/// Offset of a Pads6 record's geometry block data: the record type byte, then 4 length-prefixed blocks (name and the
/// three blocks after it), then the geometry block's own 4-byte length.
fn pad_geometry_offset(r: &[u8]) -> crate::Result<usize> {
    let mut o = 1usize;
    for _ in 0..4 {
        o += 4 + u32_at(r, o)?;
    }
    Ok(o + 4)
}

fn patch_record(
    rec: Rec,
    shape_based: bool,
    r: &mut Vec<u8>,
    xf: &Xf,
    lf: &dyn Fn(u8) -> crate::Result<u8>,
) -> crate::Result<()> {
    match rec {
        Rec::Components => {
            let mut t = r[4..].to_vec();
            let text = String::from_utf8_lossy(&t).to_string();
            let grab = |k: &str| {
                text.split('|')
                    .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
                    .unwrap_or_default()
            };
            let p = xf.p(Point::new(len_of(&grab("X")), len_of(&grab("Y"))));
            set_key(&mut t, "X", |_| mil_text(p.x))?;
            set_key(&mut t, "Y", |_| mil_text(p.y))?;
            if xf.turns() {
                set_key(&mut t, "ROTATION", |v| rot_text(xf.a_part(num_of(v))))?;
            }
            if xf.mirror.is_some() {
                set_key(&mut t, "LAYER", |v| {
                    if v.eq_ignore_ascii_case("BOTTOM") {
                        "TOP"
                    } else {
                        "BOTTOM"
                    }
                    .to_string()
                })?;
            }
            r.truncate(4);
            r.extend_from_slice(&t);
            refresh_len(r, Framing::Text);
        }
        Rec::Pads => {
            let g = pad_geometry_offset(r)?;
            xf_i32(r, g + 13, xf)?;
            if xf.turns() {
                let a = get_f64(r, g + 52)?;
                set_f64(r, g + 52, xf.a_part(a))?;
            }
            if xf.mirror.is_some() {
                // V7 layer code at geometry 114 (top SMD 0x01000001 / bottom 0x0100FFFF / multi-layer 0x0103000F on
                // every corpus pad): RefEDA takes the SMD pad's side from it – a flipped pad with only the layer byte
                // changed still reported Top Layer (oracle R20261102T1725)
                flip_head_layer_v7(r, g, Some(114), xf, lf)?;
                // top ↔ bottom size (x, y at 21 / 37) and shape (49 / 51)
                for k in 0..8 {
                    r.swap(g + 21 + k, g + 37 + k);
                }
                r.swap(g + 49, g + 51);
                masks::flip_tenting(rec, r)?;
                // the pad's own frame is mirrored in Y (the model's flip): a slot turned against its pad turns the
                // other way – per-layer block byte 262 = hole type (2 = slot), f64 at 267 = its angle (Q-148: a
                // library pad with a slot at 90° was refused by the self-check after a flip, 90 in the file / 270
                // in the editor)
                let per = g + u32_at(r, g - 4)?;
                if per + 4 + 275 <= r.len() && r[per + 4 + 262] == 2 {
                    let a = get_f64(r, per + 4 + 267)?;
                    if a != 0.0 {
                        set_f64(r, per + 4 + 267, tr_model::units::norm_deg(-a))?;
                    }
                }
                // per-layer block (6th): the 32-entry shape / corner-radius tables at 532 / 564 must be uniform –
                // otherwise their top / bottom entries would have to swap too (not done yet)
                let per = g + u32_at(r, g - 4)?;
                if per + 4 <= r.len() {
                    let n = u32_at(r, per)?;
                    let blk = r.get(per + 4..per + 4 + n).unwrap_or(&[]);
                    for t in [532usize, 564] {
                        if let Some(tab) = blk.get(t..t + 32) {
                            if tab.iter().any(|&x| x != tab[0]) {
                                return Err(err(
                                    "flip: a pad with per-layer shapes cannot be flipped and saved yet",
                                ));
                            }
                        }
                    }
                }
            }
        }
        Rec::Texts => {
            xf_i32(r, 5 + 13, xf)?;
            xf_angle(r, 5 + 27, xf)?;
            if xf.mirror.is_some() {
                flip_head_layer_v7(r, 5, v7_offset(Rec::Texts), xf, lf)?;
                let m = r.get_mut(5 + 35).ok_or_else(|| err("record too short"))?;
                *m = u8::from(*m == 0);
            }
        }
        Rec::Tracks => {
            xf_i32(r, 5 + 13, xf)?;
            xf_i32(r, 5 + 21, xf)?;
            flip_head_layer_v7(r, 5, v7_offset(Rec::Tracks), xf, lf)?;
        }
        Rec::Fills => {
            let c1 = Point::new(
                from_refeda(get_i32(r, 5 + 13)?),
                from_refeda(get_i32(r, 5 + 17)?),
            );
            let c2 = Point::new(
                from_refeda(get_i32(r, 5 + 21)?),
                from_refeda(get_i32(r, 5 + 25)?),
            );
            let (c1, c2) = match xf.mirror {
                Some(ax) => {
                    let mid = Point::new((c1.x + c2.x) / 2, (c1.y + c2.y) / 2);
                    let nm = mid.mirrored_x(ax);
                    (nm + (c1 - mid), nm + (c2 - mid))
                }
                None => (c1, c2),
            };
            let (a, b) = if xf.theta != 0.0 {
                tr_model::board::rotate_fill(c1, c2, xf.pivot, xf.theta)
            } else {
                (c1, c2)
            };
            flip_head_layer_v7(r, 5, v7_offset(Rec::Fills), xf, lf)?;
            for (o, p) in [(13, a + xf.d), (21, b + xf.d)] {
                set_i32(r, 5 + o, to_refeda(p.x))?;
                set_i32(r, 5 + o + 4, to_refeda(p.y))?;
            }
            xf_angle(r, 5 + 29, xf)?;
        }
        Rec::Arcs => {
            xf_i32(r, 5 + 13, xf)?;
            if xf.turns() {
                let (s0, e0) = (get_f64(r, 5 + 25)?, get_f64(r, 5 + 33)?);
                let (s1, e1) = xf.arc(s0, e0);
                set_f64(r, 5 + 25, s1)?;
                set_f64(r, 5 + 33, e1)?;
            }
            flip_head_layer_v7(r, 5, v7_offset(Rec::Arcs), xf, lf)?;
        }
        Rec::Vias => {
            xf_i32(r, 5 + 13, xf)?;
            if xf.mirror.is_some() {
                // a via of a flipped component (Q-096 phase 5): the span counted from the other side, and the
                // tenting of a via with a manual mask opening (mode byte 66 = 2: head flag bits) changes sides
                if r.len() < 5 + 31 {
                    return Err(err("via record too short"));
                }
                let (a, b) = (lf(r[5 + 29])?, lf(r[5 + 30])?);
                (r[5 + 29], r[5 + 30]) = (b, a);
                masks::flip_tenting(rec, r)?;
            }
        }
        Rec::Regions | Rec::Bodies => {
            let (old, new) = flip_head_layer_v7(r, 5, None, xf, lf)?;
            xf_record_with_props(r, xf, rec == Rec::Bodies, shape_based, (old, new))?;
        }
    }
    Ok(())
}

#[path = "pcbwrite_text_flags.rs"]
mod text_flags;
use text_flags::TextFlags;

#[path = "pcbwrite_bodies.rs"]
mod bodies;
#[path = "pcbwrite_masks.rs"]
mod masks;
use bodies::{finish_extruded_body, old_form_to_board};

/// Write `edited` (read from `template` and then moved / rotated) to `path`.
pub fn write_pcbdoc(
    edited: &Board,
    template: &[u8],
    path: &std::path::Path,
) -> crate::Result<PcbWriteStats> {
    let (orig, _, map) = read_pcbdoc_mapped(edited.name(), template)?;
    // writer v9 (QUEUE Q-096): components and nets the edited board no longer has are taken out of the raw streams
    // first (`pcbwrite_remove`); everything below then works on a file that never held them
    let removal = crate::pcbwrite_remove::Removal::find(&orig, edited, &map)?;
    if removal.is_empty() {
        return write_pcbdoc_on(edited, template, path, orig, map, None, 0);
    }
    let renewed = renew_moved_texts(&orig, edited);
    let edited = renewed.as_ref().unwrap_or(edited);
    let mut streams = crate::pcbwrite_remove::read_streams(template)?;
    let dropped = crate::pcbwrite_remove::remove_from_streams(&mut streams, &removal)?;
    let (reduced, reduced_map) = removal.reduce(&orig, &map, &dropped);
    let bytes = crate::records::compound_like_bytes(Some(template), &streams)?;
    // the pass and the reduced board must agree: what the reader makes of the reduced file has exactly the records
    // of the reduced source map and is the reduced board, object for object
    let (rb, _, rmap) = read_pcbdoc_mapped(edited.name(), &bytes)?;
    let recs = |m: &crate::pcbdoc::SourceMap| {
        m.recs
            .values()
            .copied()
            .collect::<std::collections::HashSet<_>>()
    };
    let why = if recs(&rmap) != recs(&reduced_map) {
        Some("the records of the file and of the board differ".to_string())
    } else if rmap.nets.len() != reduced_map.nets.len() {
        Some("the nets of the file and of the board differ".to_string())
    } else {
        board_difference_by_value(&rb, &reduced)
    };
    if let Some(why) = why {
        return Err(err(format!(
            "removing records from the board file failed its self-check, file not replaced: {}",
            why.chars().take(2000).collect::<String>()
        )));
    }
    write_pcbdoc_on(
        edited,
        &bytes,
        path,
        reduced,
        reduced_map,
        Some(&orig),
        removal.count() + dropped.count(),
    )
}

/// Change Component Footprint moves the placed designator / comment strings of the old component to the new one:
/// they keep their object ids, but their records go with the old component and are written again with the new one,
/// after every string of the file. The board handed to the writer gets them in that order – every string of every
/// added component anew (same values, new ids), component by component. `None` = no string moved.
fn renew_moved_texts(orig: &Board, edited: &Board) -> Option<Board> {
    let added =
        |c: Option<tr_model::ComponentId>| c.is_some_and(|c| orig.components().get(c).is_none());
    if !edited
        .texts()
        .iter()
        .any(|t| added(t.component) && orig.texts().get(t.id).is_some())
    {
        return None;
    }
    let mut b = BoardBuilder::from_board(edited.clone());
    let comps: Vec<tr_model::ComponentId> = edited
        .components()
        .iter()
        .filter(|c| added(Some(c.id)))
        .map(|c| c.id)
        .collect();
    for c in comps {
        let texts: Vec<tr_model::Text> = edited
            .texts()
            .iter()
            .filter(|t| t.component == Some(c))
            .cloned()
            .collect();
        for t in texts {
            b.remove(t.id);
            let id = b.add_text(t.layer, t.position, t.height, &t.text);
            if let Some(x) = b.text_mut(id) {
                *x = tr_model::Text { id, ..t };
            }
        }
    }
    Some(b.build())
}

/// Why a component or a net cannot be removed from this board file (the name of the stream in the way), if so –
/// asked by the Engineering Change Order window at Validate (QUEUE Q-096).
pub fn removal_refusal(template: &[u8]) -> Option<String> {
    crate::pcbwrite_remove::removal_refusal(template)
}

/// The writer proper. `orig` / `map` = the board and the source map of `template`; `named` = the board whose
/// classes and differential pairs the template's `Classes6` / `DifferentialPairs6` records spell (the file before a
/// removal pass – those streams name nets and components by NAME and are not touched by the pass); `removed` = records
/// the removal pass dropped.
fn write_pcbdoc_on(
    edited: &Board,
    template: &[u8],
    path: &std::path::Path,
    orig: Board,
    mut map: crate::pcbdoc::SourceMap,
    named: Option<&Board>,
    removed: usize,
) -> crate::Result<PcbWriteStats> {
    let named: &Board = named.unwrap_or(&orig);
    // nets added in the editor (Paste Special › Keep net name, Q-059): appended to `Nets6`, so the file's own net
    // indices stay and new primitives can name the new ones
    let new_nets: Vec<crate::pcbwrite_nets::NewNet> = edited
        .nets()
        .iter()
        .filter(|n| !map.nets.contains(&n.id))
        .map(|n| crate::pcbwrite_nets::NewNet {
            name: n.name.clone(),
            color: n.color,
            hidden: n.hide_connections,
            keep_loops: n.keep_loops,
        })
        .collect();
    if new_nets.iter().any(|n| orig.net_by_name(&n.name).is_some()) {
        return Err(err(
            "a net added in the editor has the name of a net of the file",
        ));
    }
    map.nets.extend(
        edited
            .nets()
            .iter()
            .filter(|n| !map.nets.contains(&n.id))
            .map(|n| n.id)
            .collect::<Vec<_>>(),
    );
    let donors = Donors::load(edited, orig.components().len())?;
    let (plan, mut structure) = plan(&orig, edited, &map, &donors)?;
    let n_copper = orig.copper_count();
    let flip_layer = |id: u8| -> crate::Result<u8> {
        let Some(l) = crate::pcbdoc::layer_of(id, &map.copper) else {
            return Ok(id);
        };
        crate::pcbdoc::layer_id(l.flipped(n_copper), &map.copper)
            .ok_or_else(|| err(format!("flip: layer {l:?} has no counterpart in the file")))
    };
    let mut by_stream: HashMap<Rec, HashMap<usize, Xf>> = HashMap::new();
    for ((rec, ix), xf) in &plan {
        by_stream.entry(*rec).or_default().insert(*ix, *xf);
    }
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
    let mut stats = PcbWriteStats {
        patched: plan.len(),
        deleted: removed,
        ..Default::default()
    };
    let mut classes_added = 0usize;
    {
        let mut uids = crate::pcbwrite_nets::all_uids(&streams);
        if crate::pcbwrite_nets::rename_nets(&mut streams, &structure.net_names)? {
            stats.patched += structure.net_names.len();
            stats.streams.push("Nets6/Data".into());
        }
        if crate::pcbwrite_nets::patch_net_keys(&mut streams, &structure.net_keys)? {
            stats.patched += structure.net_keys.len();
            stats.streams.push("Nets6/Data".into());
        }
        let n = crate::pcbwrite_nets::append_nets(&mut streams, &new_nets, &mut uids)?;
        if n > 0 {
            stats.added += n;
            stats.streams.push("Nets6/Data".into());
        }
        if crate::pcbwrite_nets::write_component_classes(
            &mut streams,
            named.component_classes(),
            edited.component_classes(),
            &mut uids,
        )? {
            stats.patched += 1;
            stats.streams.push("Classes6/Data".into());
        }
        // net classes, differential pairs and their classes (Q-054): compared by NAME, so a renamed net renames
        // the member / the pair's net in their records too
        use crate::pcbwrite_nets::{
            net_class_rows, pair_class_rows, polygon_class_rows, write_classes, write_diff_pairs,
        };
        for (kind, what, o, e) in [
            ("0", "net", net_class_rows(named), net_class_rows(edited)),
            (
                "6",
                "differential pair",
                pair_class_rows(named),
                pair_class_rows(edited),
            ),
            // polygon classes (Q-101)
            (
                "7",
                "polygon",
                polygon_class_rows(named),
                polygon_class_rows(edited),
            ),
        ] {
            if let Some(n) = write_classes(&mut streams, kind, what, &o, &e, &mut uids)? {
                stats.patched += 1;
                classes_added += n;
                if !stats.streams.iter().any(|s| s == "Classes6/Data") {
                    stats.streams.push("Classes6/Data".into());
                }
            }
        }
        let (p, a, d) = write_diff_pairs(&mut streams, named, edited, &mut uids)?;
        if p + a + d > 0 {
            stats.patched += p;
            classes_added += a + d;
            stats.streams.push("DifferentialPairs6/Data".into());
        }
    }
    // the own parameter lists of file components (Q-054 phase 6); the lists of added components follow their
    // records below
    if !structure.comp_params.is_empty() {
        let want: std::collections::BTreeMap<usize, crate::pcbwrite_params::Wanted> = structure
            .comp_params
            .iter()
            .map(|(ix, (des, list))| {
                (
                    *ix,
                    crate::pcbwrite_params::Wanted {
                        uid: None,
                        designator: des,
                        list,
                    },
                )
            })
            .collect();
        let n = crate::pcbwrite_params::write_parameters(&mut streams, &want)?;
        if n > 0 {
            stats.patched += n;
            stats.streams.push("PrimitiveParameters/Data".into());
        }
    }
    // a new net class / pair takes an object id in the read order: everything read after it is numbered anew
    stats.added += classes_added;
    // component copies (UX baseline gap 7b): the template's records per stream paired with the copy's parts
    let clones = clone_sets(&orig, edited, &map, &structure, &streams, &donors)?;
    if clone_streams(&mut streams, &clones, &donors, &orig)? {
        stats.streams.push("Models/Data".into());
    }
    if !clones.is_empty() {
        let mut g: HashMap<u32, usize> = HashMap::new();
        let n_old_regions = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "Regions6/Data")
            .map_or(0, |(_, d)| frames(d, Framing::Bin).len());
        for c in &clones {
            *g.entry(GUID_KIND_COMPONENT).or_default() += 1;
            for (rec, _, _) in &c.parts {
                match rec {
                    Rec::Pads => *g.entry(GUID_KIND_PAD).or_default() += 1,
                    Rec::Tracks => *g.entry(GUID_KIND_TRACK).or_default() += 1,
                    Rec::Arcs => *g.entry(GUID_KIND_ARC).or_default() += 1,
                    Rec::Fills => *g.entry(GUID_KIND_FILL).or_default() += 1,
                    Rec::Texts => *g.entry(GUID_KIND_TEXT).or_default() += 1,
                    Rec::Vias => *g.entry(GUID_KIND_VIA).or_default() += 1,
                    Rec::Bodies => {
                        *g.entry(GUID_KIND_BODY).or_default() += 1;
                        *g.entry(GUID_KIND_SB_BODY).or_default() += 1;
                    }
                    Rec::Regions => {
                        structure.add_regions += 1;
                        *structure.region_ins.entry(n_old_regions).or_default() += 1;
                    }
                    _ => {}
                }
            }
            *g.entry(GUID_KIND_TEXT).or_default() += c.own_texts.len();
        }
        structure.clone_guids = g;
    }
    // re-poured polygons: their old fill records (head polygon index at body 5..7) and one template per polygon
    // (its first old fill record, else a fill record on the same layer)
    let mut fill_tpl: HashMap<u16, usize> = HashMap::new();
    if !structure.fills.is_empty() {
        let poly_of = |r: &[u8]| u16::from_le_bytes([r[10], r[11]]);
        let get = |key: &str| {
            streams
                .iter()
                .find(|(n, _)| n.trim_start_matches('/') == key)
                .map(|(_, d)| d.clone())
                .unwrap_or_default()
        };
        let plain = get("Regions6/Data");
        let sb = get("ShapeBasedRegions6/Data");
        let pf = frames(&plain, Framing::Bin);
        let sf = frames(&sb, Framing::Bin);
        if pf.len() != sf.len()
            || pf
                .iter()
                .zip(&sf)
                .any(|(a, b)| plain.get(a.0 + 5..a.0 + 23) != sb.get(b.0 + 5..b.0 + 23))
        {
            return Err(err(
                "Regions6 and ShapeBasedRegions6 do not hold the same records – repoured fills not saved",
            ));
        }
        for (ix, (a, b)) in pf.iter().enumerate() {
            let r = &plain[*a..*b];
            if r.len() < 12 {
                continue;
            }
            let pi = poly_of(r);
            if structure.fills.contains_key(&pi) {
                structure.del_regions.insert(ix);
                // a pour moved to another layer takes a fill record of that layer as its template (below)
                if !structure.relayer_polys.contains(&pi) {
                    fill_tpl.entry(pi).or_insert(ix);
                }
            }
        }
        for (pi, pid) in &structure.fills {
            let p = edited.polygon(*pid).expect("polygon");
            if !fill_tpl.contains_key(pi) {
                let layer = crate::pcbdoc::layer_id(p.layer, &map.copper)
                    .ok_or_else(|| err(format!("layer {:?} cannot be written", p.layer)))?;
                let t = pf.iter().position(|(a, b)| {
                    let r = &plain[*a..*b];
                    r.len() >= 12 && poly_of(r) != 0xffff && r[5] == layer
                });
                match t {
                    Some(t) => {
                        fill_tpl.insert(*pi, t);
                    }
                    None if p.fill.as_ref().is_none_or(|f| f.is_empty()) => {}
                    None => return Err(err(
                        "the file has no pour fill record on this layer to copy for the new fill",
                    )),
                }
            }
            structure.add_regions += p.fill.as_ref().map_or(0, |f| f.len());
            if let Some(t) = fill_tpl.get(pi) {
                *structure.region_ins.entry(*t).or_default() +=
                    p.fill.as_ref().map_or(0, |f| f.len());
            }
        }
    }
    // deleted polygon pours (UX baseline gap 8d): their fill records (head polygon index) are dropped from both region
    // streams; their lattice tracks go as deleted tracks (Q-121 part 3); any other fill record (arcs …) is not saved yet
    if !structure.del_polys.is_empty() {
        let poly_of = |r: &[u8]| u16::from_le_bytes([r[10], r[11]]) as usize;
        let get = |key: &str| {
            streams
                .iter()
                .find(|(n, _)| n.trim_start_matches('/') == key)
                .map(|(_, d)| d.clone())
                .unwrap_or_default()
        };
        for key in ["Tracks6/Data", "Arcs6/Data", "Fills6/Data", "Vias6/Data"] {
            let d = get(key);
            // Q-121 part 3: the lattice tracks of a deleted hatched / outline-only pour are deleted with it (the board
            // no longer has them) – only a fill record that stays in the file blocks the deletion
            let gone = |ix: usize| key == "Tracks6/Data" && structure.del_tracks.contains(&ix);
            if frames(&d, Framing::Bin)
                .iter()
                .enumerate()
                .any(|(ix, (a, b))| {
                    b - a >= 12 && structure.del_polys.contains(&poly_of(&d[*a..*b])) && !gone(ix)
                })
            {
                return Err(err(format!(
                    "deleting a hatched / outline polygon pour (fill records in {key}) is not saved yet"
                )));
            }
        }
        let plain = get("Regions6/Data");
        let sb = get("ShapeBasedRegions6/Data");
        let pf = frames(&plain, Framing::Bin);
        let sf = frames(&sb, Framing::Bin);
        if pf.len() != sf.len()
            || pf
                .iter()
                .zip(&sf)
                .any(|(a, b)| plain.get(a.0 + 5..a.0 + 23) != sb.get(b.0 + 5..b.0 + 23))
        {
            return Err(err(
                "Regions6 and ShapeBasedRegions6 do not hold the same records – polygon deletion not saved",
            ));
        }
        for (ix, (a, b)) in pf.iter().enumerate() {
            if b - a >= 12 && structure.del_polys.contains(&poly_of(&plain[*a..*b])) {
                structure.del_regions.insert(ix);
            }
        }
    }
    // added polygon pours (Place › Polygon Pour): their fill records go right after the last pour fill record of the
    // file (the pour block stays contiguous and ordered by polygon index – the new polygons come last; a file without
    // pour fill records gets them at the end, before added free regions) – UNVERIFIED in RefEDA (S2 round trip)
    let n_orig_polys = orig.polygons().len();
    let mut poly_fill_at = usize::MAX;
    let mut poly_fill_tpl: HashMap<u8, Vec<u8>> = HashMap::new();
    if !structure.add_polys.is_empty() {
        let plain = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "Regions6/Data")
            .map(|(_, d)| d.clone())
            .unwrap_or_default();
        let pf = frames(&plain, Framing::Bin);
        let poly_of = |r: &[u8]| u16::from_le_bytes([r[10], r[11]]);
        poly_fill_at = pf
            .iter()
            .rposition(|(a, b)| {
                let r = &plain[*a..*b];
                r.len() >= 12 && poly_of(r) != 0xffff
            })
            .map_or(pf.len(), |k| k + 1);
        let mut n = 0;
        for id in &structure.add_polys {
            let p = edited.polygon(*id).expect("added polygon");
            let layer = crate::pcbdoc::layer_id(p.layer, &map.copper)
                .ok_or_else(|| err(format!("layer {:?} cannot be written", p.layer)))?;
            // template: a pour fill record of the file on this layer, else the corpus form of a region record
            if let std::collections::hash_map::Entry::Vacant(v) = poly_fill_tpl.entry(layer) {
                let t = pf.iter().find(|(a, b)| {
                    let r = &plain[*a..*b];
                    r.len() >= 12 && poly_of(r) != 0xffff && r[5] == layer
                });
                v.insert(match t {
                    Some((a, b)) => plain[*a..*b].to_vec(),
                    None => {
                        let dummy = tr_model::Region {
                            id: tr_model::RegionId(0),
                            layer: p.layer,
                            shape: tr_model::Shape {
                                outer: tr_model::Contour::from_points([]),
                                holes: Vec::new(),
                            },
                            kind: tr_model::RegionKind::Copper,
                            net: None,
                            component: None,
                            flags: Default::default(),
                            pad: None,
                            cavity_height: 0,
                        };
                        new_free_region_record(&dummy, &[], &map, false)?
                    }
                });
            }
            n += p.fill.as_ref().map_or(0, |f| f.len());
        }
        structure.add_regions += n;
        if n > 0 {
            *structure.region_ins.entry(poly_fill_at).or_default() += n;
        }
    }
    // the fill records of the added polygons (both region streams: plain rings / shape-based outer ring)
    let added_poly_fills = |shape_based: bool| -> crate::Result<Vec<u8>> {
        let mut out = Vec::new();
        for (k, id) in structure.add_polys.iter().enumerate() {
            let p = edited.polygon(*id).expect("added polygon");
            let layer = crate::pcbdoc::layer_id(p.layer, &map.copper).expect("checked");
            let pi = u16::try_from(n_orig_polys + k).map_err(|_| err("too many polygons"))?;
            for (j, sh) in p.fill.iter().flatten().enumerate() {
                out.extend_from_slice(&new_fill_record(
                    sh,
                    &poly_fill_tpl[&layer],
                    pi,
                    j,
                    shape_based,
                )?);
            }
        }
        Ok(out)
    };
    // added free regions (Place › Solid Region): appended after the last region record of both streams – counted
    // like the pour fills' inserts (`region_ins` at the old record count = the end) so the region GUID entries follow
    if !structure.add_free_regions.is_empty() {
        let n_old = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "Regions6/Data")
            .map_or(0, |(_, d)| frames(d, Framing::Bin).len());
        let k = structure.add_free_regions.len();
        structure.add_regions += k;
        *structure.region_ins.entry(n_old).or_default() += k;
    }
    // added texts: one WideStrings6 entry each with the next free index (corpus: every text has an entry); a file
    // without the stream (the synthetic sample) keeps the 8-bit string only – Latin-1 then
    let wide_add: Vec<(u32, String)> = {
        let w = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "WideStrings6/Data")
            .map(|(_, d)| crate::pcbdoc::wide_strings(d));
        match w {
            Some(w) => {
                let next = w.keys().max().map_or(0, |m| m + 1);
                structure
                    .add_texts
                    .iter()
                    .enumerate()
                    .map(|(k, id)| {
                        (
                            next + k as u32,
                            edited.texts().get(*id).expect("added text").text.clone(),
                        )
                    })
                    .collect()
            }
            None => {
                for id in &structure.add_texts {
                    let t = &edited.texts().get(*id).expect("added text").text;
                    if !t.chars().all(|c| (c as u32) < 256) {
                        return Err(err(
                            "this board has no Unicode string table – a new text can hold Latin-1 characters only",
                        ));
                    }
                }
                Vec::new()
            }
        }
    };
    // copied component texts (gap 7b): a new WideStrings6 entry each (after the added texts' ones) when the template
    // record has one
    let mut clone_wide: HashMap<u64, u32> = HashMap::new();
    let mut clone_wide_add: Vec<(u32, String)> = Vec::new();
    if !clones.is_empty() {
        let tdata = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "Texts6/Data")
            .map(|(_, d)| d.clone())
            .unwrap_or_default();
        let tfr = frames(&tdata, Framing::Blocks(2));
        let w = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "WideStrings6/Data")
            .map(|(_, d)| crate::pcbdoc::wide_strings(d));
        if let Some(w) = w {
            let mut next = w.keys().max().map_or(0, |m| m + 1) + wide_add.len() as u32;
            let donor_texts = donors.recs.get(&Rec::Texts);
            for c in &clones {
                for &(rec, ix, pid) in &c.parts {
                    if rec != Rec::Texts {
                        continue;
                    }
                    let tpl: &[u8] = match ix.checked_sub(DONOR_BASE) {
                        Some(k) => match donor_texts.and_then(|v| v.get(k)) {
                            Some(r) => r,
                            None => continue,
                        },
                        None => match tfr.get(ix) {
                            Some((a, b)) => &tdata[*a..*b],
                            None => continue,
                        },
                    };
                    if u32_at(tpl, 1)? < 119 {
                        continue;
                    }
                    let t = edited
                        .texts()
                        .get(tr_model::TextId(pid.0))
                        .expect("copied text");
                    clone_wide.insert(pid.0, next);
                    clone_wide_add.push((next, t.text.clone()));
                    next += 1;
                }
                // the component's own strings: a new text record always has room for the entry
                for tid in &c.own_texts {
                    let t = edited.texts().get(*tid).expect("own text");
                    clone_wide.insert(tid.0, next);
                    clone_wide_add.push((next, t.text.clone()));
                    next += 1;
                }
            }
        }
    }
    // edited text strings (writer v4): WideStrings6 index of each edited Texts6 record (geometry byte 115)
    let mut wide_new: HashMap<u32, String> = HashMap::new();
    if !structure.text_strings.is_empty() {
        let data = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "Texts6/Data")
            .map(|(_, d)| d.as_slice())
            .unwrap_or_default();
        for (ix, (a, b)) in frames(data, Framing::Blocks(2)).iter().enumerate() {
            let Some(t) = structure.text_strings.get(&ix) else {
                continue;
            };
            let g_len = u32_at(&data[*a..*b], 1)?;
            if g_len >= 119 {
                let g = &data[a + 5..a + 5 + g_len];
                wide_new.insert(
                    u32::from_le_bytes([g[115], g[116], g[117], g[118]]),
                    t.clone(),
                );
            } else if !t.chars().all(|c| (c as u32) < 256) {
                return Err(err(
                    "this text record has no Unicode entry – only Latin-1 characters can be saved",
                ));
            }
        }
    }
    // the record index the pads of component copies get in the written `Pads6` (the file's kept records, then the
    // added pads and the copies' pads by id – the order of the tail below): the custom-shape region of a copied
    // pad names its pad by that index (`PADINDEX`, 1-based). Q-148: the region kept the index its pad has in the
    // library footprint, which is another pad on every board that is not empty – the self-check refused the save
    let pad_rec_after: HashMap<u64, usize> = {
        let kept = streams
            .iter()
            .find(|(n, _)| n.trim_start_matches('/') == "Pads6/Data")
            .map_or(0, |(_, d)| frames(d, Framing::Blocks(6)).len())
            .saturating_sub(structure.del_pads.len());
        let mut tail: Vec<u64> = structure
            .add_pads
            .iter()
            .map(|p| p.0)
            .chain(
                clones
                    .iter()
                    .flat_map(|c| c.parts.iter().filter(|q| q.0 == Rec::Pads).map(|q| q.2 .0)),
            )
            .collect();
        tail.sort_unstable();
        tail.into_iter()
            .enumerate()
            .map(|(k, id)| (id, kept + k))
            .collect()
    };
    let mut wide_done: std::collections::HashSet<u32> = Default::default();
    for (name, data) in streams.iter_mut() {
        let key = name.trim_start_matches('/');
        if key == "WideStrings6/Data"
            && !(wide_new.is_empty() && wide_add.is_empty() && clone_wide_add.is_empty())
        {
            *data = with_wide_strings(data, &wide_new, &mut wide_done)?;
            // entries of added texts (board Place › String) and copied component texts: appended with the next free
            // indices
            for (ix, t) in wide_add.iter().chain(&clone_wide_add) {
                let mut units: Vec<u16> = t.encode_utf16().collect();
                units.push(0);
                data.extend(ix.to_le_bytes());
                data.extend(((units.len() * 2) as u32).to_le_bytes());
                for u in units {
                    data.extend(u.to_le_bytes());
                }
            }
            stats.streams.push(name.clone());
            continue;
        }
        let (rec, framing): (Rec, Framing) = match key {
            "Components6/Data" => (Rec::Components, Framing::Text),
            "Pads6/Data" => (Rec::Pads, Framing::Blocks(6)),
            "Tracks6/Data" => (Rec::Tracks, Framing::Bin),
            "Arcs6/Data" => (Rec::Arcs, Framing::Bin),
            "Vias6/Data" => (Rec::Vias, Framing::Bin),
            "Fills6/Data" => (Rec::Fills, Framing::Bin),
            "Texts6/Data" => (Rec::Texts, Framing::Blocks(2)),
            "Regions6/Data" | "ShapeBasedRegions6/Data" => (Rec::Regions, Framing::Bin),
            "ComponentBodies6/Data" | "ShapeBasedComponentBodies6/Data" => {
                (Rec::Bodies, Framing::Bin)
            }
            _ => continue,
        };
        let empty = HashMap::new();
        let del = match rec {
            Rec::Tracks => Some(&structure.del_tracks),
            Rec::Vias => Some(&structure.del_vias),
            Rec::Arcs => Some(&structure.del_arcs),
            Rec::Fills => Some(&structure.del_fills),
            Rec::Texts => Some(&structure.del_texts),
            Rec::Regions => Some(&structure.del_regions),
            Rec::Pads => Some(&structure.del_pads),
            _ => None,
        };
        let adds = match rec {
            Rec::Tracks => !structure.add_tracks.is_empty(),
            Rec::Vias => !structure.add_vias.is_empty(),
            Rec::Arcs => !structure.add_arcs.is_empty(),
            Rec::Fills => !structure.add_fills.is_empty(),
            Rec::Texts => !structure.add_texts.is_empty(),
            Rec::Regions => {
                !structure.fills.is_empty()
                    || !structure.add_free_regions.is_empty()
                    || !structure.add_polys.is_empty()
            }
            Rec::Pads => !structure.add_pads.is_empty(),
            _ => false,
        } || (!clones.is_empty()
            && (rec != Rec::Vias
                || clones
                    .iter()
                    .any(|c| c.parts.iter().any(|q| q.0 == Rec::Vias))));
        let flags = (rec == Rec::Components
            && (!structure.comp_flags.is_empty() || !structure.comp_keys.is_empty()))
            || (rec == Rec::Texts && !structure.text_strings.is_empty())
            || structure.props.keys().any(|(r, _)| *r == rec);
        let structural = adds || del.is_some_and(|d| !d.is_empty()) || flags;
        let p = match by_stream.get(&rec) {
            Some(p) => p,
            None if structural => &empty,
            None => continue,
        };
        let shape_based = key.starts_with("ShapeBased");
        let fr = frames(data, framing);
        let mut out = Vec::with_capacity(data.len() + 64);
        let all_recs: Vec<&[u8]> = fr.iter().map(|(s, e)| &data[*s..*e]).collect();
        for (ix, (s, e)) in fr.iter().enumerate() {
            if rec == Rec::Regions && structure.region_ins.contains_key(&ix) {
                // the new fill records of every polygon whose template (first old fill record) is this one
                for (pi, pid) in &structure.fills {
                    if fill_tpl.get(pi) != Some(&ix) {
                        continue;
                    }
                    let p = edited.polygon(*pid).expect("polygon");
                    for (k, sh) in p.fill.iter().flatten().enumerate() {
                        out.extend_from_slice(&new_fill_record(
                            sh,
                            all_recs[ix],
                            *pi,
                            k,
                            shape_based,
                        )?);
                    }
                }
                if ix == poly_fill_at {
                    out.extend_from_slice(&added_poly_fills(shape_based)?);
                }
            }
            if del.is_some_and(|d| d.contains(&ix)) {
                continue;
            }
            let mut r = data[*s..*e].to_vec();
            if let Some(xf) = p.get(&ix) {
                patch_record(rec, shape_based, &mut r, xf, &flip_layer)?;
            }
            if let Some(pp) = structure.props.get(&(rec, ix)) {
                if r.len() < 14 {
                    return Err(err("record too short for a property edit"));
                }
                for (o, v) in &pp.i32s {
                    set_i32(&mut r, 5 + o, *v)?;
                }
                for (o, v) in &pp.f64s {
                    set_f64(&mut r, 5 + o, *v)?;
                }
                for (o, v) in &pp.u8s {
                    *r.get_mut(5 + o)
                        .ok_or_else(|| err("record too short for a byte property"))? = *v;
                }
                if let Some(l) = pp.layer {
                    if let Some(o) = v7_offset(rec) {
                        let old = r[5];
                        set_v7(&mut r, 5 + o, old, l);
                    }
                    r[5] = l;
                }
                if let Some(n) = pp.net {
                    // head of a pad record starts after its four string blocks
                    let o = if rec == Rec::Pads {
                        pad_geometry_offset(&r)? + 3
                    } else {
                        8
                    };
                    if r.len() < o + 2 {
                        return Err(err("record too short for the net index"));
                    }
                    r[o..o + 2].copy_from_slice(&n.to_le_bytes());
                }
                if let Some(l) = pp.locked {
                    // head flags: body offset 1 – for a pad the body is its geometry block (after the 4 string blocks)
                    let fo = if rec == Rec::Pads {
                        pad_geometry_offset(&r)? + 1
                    } else {
                        6
                    };
                    if r.len() < fo + 2 {
                        return Err(err("record too short for the lock flag"));
                    }
                    let mut f = u16::from_le_bytes([r[fo], r[fo + 1]]);
                    if l {
                        f &= !crate::pcbdoc::PRIM_UNLOCKED;
                    } else {
                        f |= crate::pcbdoc::PRIM_UNLOCKED;
                    }
                    r[fo..fo + 2].copy_from_slice(&f.to_le_bytes());
                }
                if let Some(m) = &pp.masks {
                    masks::patch_masks(rec, &mut r, m)?;
                }
                stats.patched += 1;
            }
            if rec == Rec::Texts {
                if let Some(t) = structure.text_strings.get(&ix) {
                    r = with_text_string(&r, t)?;
                    stats.patched += 1;
                }
            }
            if rec == Rec::Pads {
                if let Some(n) = structure.pad_names.get(&ix) {
                    r = with_pad_name(&r, n)?;
                }
            }
            if rec == Rec::Components {
                let fl = structure.comp_flags.get(&ix);
                let kv = structure.comp_keys.get(&ix);
                if fl.is_some() || kv.is_some() {
                    let mut t = r[4..].to_vec();
                    for (k, on) in fl.into_iter().flatten() {
                        set_or_add_key(&mut t, k, if *on { "TRUE" } else { "FALSE" });
                    }
                    for (k, v) in kv.into_iter().flatten() {
                        if v.contains('|') {
                            return Err(err(format!("{k}: a value may not contain '|'")));
                        }
                        set_or_add_key(&mut t, k, v);
                    }
                    r.truncate(4);
                    r.extend_from_slice(&t);
                    refresh_len(&mut r, Framing::Text);
                    stats.patched += 1;
                }
            }
            out.extend_from_slice(&r);
        }
        let end = fr.last().map(|x| x.1).unwrap_or(0);
        // records appended at the end of the stream (free adds and component copies), written in object-id order so
        // the file reads back in the editor's order
        let mut tail: Vec<(u64, Vec<u8>)> = Vec::new();
        if adds {
            let recs: Vec<&[u8]> = fr.iter().map(|(s, e)| &data[*s..*e]).collect();
            match rec {
                Rec::Tracks => {
                    for id in &structure.add_tracks {
                        let t = edited.tracks().get(*id).expect("added track");
                        let mut r = new_track_record(t, &recs, &map)?;
                        pour_track_head(&mut r, t, edited, !structure.del_polys.is_empty())?;
                        tail.push((t.id.0, r));
                    }
                }
                Rec::Vias => {
                    for id in &structure.add_vias {
                        let v = edited.vias().get(*id).expect("added via");
                        tail.push((v.id.0, new_via_record(v, &recs, &map)?));
                    }
                }
                Rec::Arcs => {
                    for id in &structure.add_arcs {
                        let a = edited.arcs().get(*id).expect("added arc");
                        tail.push((a.id.0, new_arc_record(a, &recs, &map)?));
                    }
                }
                Rec::Texts => {
                    for (k, id) in structure.add_texts.iter().enumerate() {
                        let t = edited.texts().get(*id).expect("added text");
                        let wix = wide_add.get(k).map(|w| w.0);
                        tail.push((t.id.0, new_text_record(t, &recs, &map, wix)?));
                    }
                }
                Rec::Fills => {
                    for id in &structure.add_fills {
                        let f = edited.fills().get(*id).expect("added fill");
                        tail.push((f.id.0, new_fill_rect_record(f, &recs, &map)?));
                    }
                }
                Rec::Pads => {
                    for id in &structure.add_pads {
                        let pd = edited.pads().get(*id).expect("added pad");
                        tail.push((pd.id.0, new_pad_record(pd, &recs, &orig, &map)?));
                    }
                }
                // pour fill records are written in place (above); added free regions go at the end
                Rec::Regions => {
                    if poly_fill_at == fr.len() {
                        out.extend_from_slice(&added_poly_fills(shape_based)?);
                    }
                    for id in &structure.add_free_regions {
                        let rg = edited.regions().get(*id).expect("added region");
                        tail.push((
                            rg.id.0,
                            new_free_region_record(rg, &recs, &map, shape_based)?,
                        ));
                    }
                }
                _ => {}
            }
            // component copies (UX baseline gap 7b): the template's records of this stream, moved, renumbered
            for c in &clones {
                if rec == Rec::Components {
                    let r = match c.tpl {
                        Tpl::File(ti) => clone_component_record(
                            all_recs
                                .get(ti)
                                .ok_or_else(|| err("template component record missing"))?,
                            c,
                            edited,
                        )?,
                        Tpl::Donor(_) => new_component_record(c, edited)?,
                    };
                    tail.push((c.id.0, r));
                    continue;
                }
                if rec == Rec::Texts {
                    // start from a text record of the file when it has one of the full length, else the blank one
                    let tpl = template_record(&all_recs, None)
                        .filter(|r| u32_at(r, 1).is_ok_and(|n| n >= 230));
                    for tid in &c.own_texts {
                        let t = edited
                            .texts()
                            .get(*tid)
                            .ok_or_else(|| err("own text missing"))?;
                        let wide = clone_wide.get(&tid.0).copied();
                        if wide.is_none() && !t.text.chars().all(|ch| (ch as u32) < 256) {
                            return Err(err(
                                "this file keeps no Unicode strings – only Latin-1 characters can be saved in a designator or comment",
                            ));
                        }
                        tail.push((tid.0, own_text_record(t, tpl, c.index, &map, wide)?));
                    }
                }
                for &(r0, ix, pid) in c.parts.iter().filter(|q| q.0 == rec) {
                    debug_assert_eq!(r0, rec);
                    let mut r = match ix.checked_sub(DONOR_BASE) {
                        // a record of the library footprint (the shape-based twin of a region is made from it)
                        Some(k) => {
                            let d = donors
                                .recs
                                .get(&rec)
                                .and_then(|v| v.get(k))
                                .ok_or_else(|| err("library footprint record missing"))?;
                            if let Some(t) = donors
                                .sb_bodies
                                .get(&k)
                                .filter(|_| rec == Rec::Bodies && shape_based)
                            {
                                t.clone()
                            } else if matches!(rec, Rec::Regions | Rec::Bodies) && shape_based {
                                shape_based_from_plain(d)?
                            } else {
                                d.clone()
                            }
                        }
                        None => all_recs
                            .get(ix)
                            .ok_or_else(|| err("template record missing"))?
                            .to_vec(),
                    };
                    patch_record(rec, shape_based, &mut r, &c.xf, &flip_layer)?;
                    let g = if rec == Rec::Pads {
                        pad_geometry_offset(&r)?
                    } else {
                        5
                    };
                    if r.len() < g + 9 {
                        return Err(err("template record too short"));
                    }
                    r[g + 7..g + 9].copy_from_slice(&(c.index as u16).to_le_bytes());
                    if let Some(n) = part_net(edited, rec, pid) {
                        r[g + 3..g + 5].copy_from_slice(&net_index(n, &map)?.to_le_bytes());
                    }
                    if rec == Rec::Regions {
                        if let Some(pad) = edited
                            .regions()
                            .get(tr_model::RegionId(pid.0))
                            .and_then(|x| x.pad)
                        {
                            let ix = pad_rec_after.get(&pad.0).ok_or_else(|| {
                                err("the pad of a custom pad shape is not among the pads of its component copy")
                            })?;
                            set_region_pad_index(&mut r, ix + 1)?;
                        }
                    }
                    // a copy is no SmartUnion member (the editor's paste clears the union index too)
                    let uo = match rec {
                        Rec::Tracks => Some(crate::smartunion::TRACK_UNION_OFFSET),
                        Rec::Arcs => Some(crate::smartunion::ARC_UNION_OFFSET),
                        _ => None,
                    };
                    if let Some(o) = uo {
                        if let Some(x) = r.get_mut(5 + o..5 + o + 4) {
                            x.copy_from_slice(&[0; 4]);
                        }
                    }
                    if rec == Rec::Texts {
                        let t = edited
                            .texts()
                            .get(tr_model::TextId(pid.0))
                            .ok_or_else(|| err("copied text missing"))?;
                        let o = c
                            .tpl_texts
                            .get(&pid.0)
                            .ok_or_else(|| err("template text missing"))?;
                        if &t.text != o {
                            r = with_text_string(&r, &t.text)?;
                        }
                        if let Some(w) = clone_wide.get(&pid.0) {
                            r[5 + 115..5 + 119].copy_from_slice(&w.to_le_bytes());
                        }
                    }
                    tail.push((pid.0, r));
                }
            }
            tail.sort_by_key(|x| x.0);
            for (_, r) in tail {
                out.extend_from_slice(&r);
            }
        }
        out.extend_from_slice(&data[end..]);
        *data = out;
        stats.streams.push(key.to_string());
    }
    // an edited text without a Unicode entry is read from its 8-bit string: Latin-1 only
    for (ix, t) in &wide_new {
        if !wide_done.contains(ix) && !t.chars().all(|c| (c as u32) < 256) {
            return Err(err(
                "this text has no Unicode entry in the file – only Latin-1 characters can be saved",
            ));
        }
    }
    if !structure.is_empty() {
        stats.added = structure.add_tracks.len()
            + structure.add_vias.len()
            + structure.add_arcs.len()
            + structure.add_fills.len()
            + structure.add_texts.len()
            + structure.add_regions
            + structure.add_pads.len()
            + structure.add_dims.len();
        stats.deleted = structure.del_tracks.len()
            + structure.del_vias.len()
            + structure.del_arcs.len()
            + structure.del_fills.len()
            + structure.del_texts.len()
            + structure.del_regions.len()
            + structure.del_pads.len()
            + structure.del_dims.len();
        if !structure.del_pads.is_empty() {
            // pads carry PrimitiveGuids / UniqueID entries on boards – not renumbered for deletes yet
            let pad_entries = streams.iter().any(|(n, d)| {
                (n.ends_with("PrimitiveGuids/Data")
                    && d.as_chunks::<24>()
                        .0
                        .iter()
                        .any(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) == 0x0E02))
                    || (n.ends_with("UniqueIDPrimitiveInformation/Data")
                        && String::from_utf8_lossy(d).contains("PRIMITIVEOBJECTID=Pad"))
            });
            if pad_entries {
                return Err(err(
                    "deleting pads on a board with pad GUID / unique-id entries is not supported yet (library footprints only)",
                ));
            }
        }
        // a file without any arc (no Arcs6 storage, e.g. the synthetic sample): create it for the new arcs
        if !structure.add_arcs.is_empty()
            && !streams
                .iter()
                .any(|(n, _)| n.trim_start_matches('/') == "Arcs6/Data")
        {
            let mut data = Vec::new();
            for id in &structure.add_arcs {
                let a = edited.arcs().get(*id).expect("added arc");
                data.extend_from_slice(&new_arc_record(a, &[], &map)?);
            }
            streams.push((
                "/Arcs6/Header".into(),
                (structure.add_arcs.len() as u32).to_le_bytes().to_vec(),
            ));
            streams.push(("/Arcs6/Data".into(), data));
            stats.streams.push("Arcs6/Data".into());
        }
        // a file without any region (no Regions6 storage – the synthetic sample, small corpus boards): create both
        // region streams
        if (!structure.add_free_regions.is_empty() || structure.add_regions > 0)
            && !streams
                .iter()
                .any(|(n, _)| n.trim_start_matches('/') == "Regions6/Data")
        {
            for (stem, sb) in [("Regions6", false), ("ShapeBasedRegions6", true)] {
                let mut data = added_poly_fills(sb)?;
                for id in &structure.add_free_regions {
                    let rg = edited.regions().get(*id).expect("added region");
                    data.extend_from_slice(&new_free_region_record(rg, &[], &map, sb)?);
                }
                streams.push((
                    format!("/{stem}/Header"),
                    (structure.add_regions as u32).to_le_bytes().to_vec(),
                ));
                streams.push((format!("/{stem}/Data"), data));
                stats.streams.push(format!("{stem}/Data"));
            }
        }
        // a file without any fill (no Fills6 storage – the synthetic sample, small corpus boards): create it
        if !structure.add_fills.is_empty()
            && !streams
                .iter()
                .any(|(n, _)| n.trim_start_matches('/') == "Fills6/Data")
        {
            let mut data = Vec::new();
            for id in &structure.add_fills {
                let f = edited.fills().get(*id).expect("added fill");
                data.extend_from_slice(&new_fill_rect_record(f, &[], &map)?);
            }
            streams.push((
                "/Fills6/Header".into(),
                (structure.add_fills.len() as u32).to_le_bytes().to_vec(),
            ));
            streams.push(("/Fills6/Data".into(), data));
            stats.streams.push("Fills6/Data".into());
        }
        // edited polygon pours (writer v7): their Polygons6 records patched key by key
        if !structure.mod_polys.is_empty() {
            let (_, d) = streams
                .iter_mut()
                .find(|(n, _)| n.trim_start_matches('/') == "Polygons6/Data")
                .ok_or_else(|| err("the file has no Polygons6 stream"))?;
            patch_polygon_records(d, &structure.mod_polys, &orig, edited, &map)?;
            stats.streams.push("Polygons6/Data".into());
        }
        // added polygon pours: one Polygons6 text record each, appended (stream created when absent)
        if !structure.add_polys.is_empty() {
            let mut add = Vec::new();
            for id in &structure.add_polys {
                add.extend_from_slice(&new_polygon_record(
                    edited.polygon(*id).expect("added polygon"),
                    &map,
                )?);
            }
            match streams
                .iter_mut()
                .find(|(n, _)| n.trim_start_matches('/') == "Polygons6/Data")
            {
                Some((_, d)) => d.extend_from_slice(&add),
                None => streams.push(("/Polygons6/Data".into(), add)),
            }
            let n = (n_orig_polys + structure.add_polys.len()) as u32;
            match streams
                .iter_mut()
                .find(|(n, _)| n.trim_start_matches('/') == "Polygons6/Header")
            {
                Some((_, d)) if d.len() >= 4 => d[0..4].copy_from_slice(&n.to_le_bytes()),
                Some((_, d)) => *d = n.to_le_bytes().to_vec(),
                None => streams.push(("/Polygons6/Header".into(), n.to_le_bytes().to_vec())),
            }
            stats.streams.push("Polygons6/Data".into());
        }
        // deleted file dimensions: their records dropped; a kept record's VINDEXFORSAVE that held its old index
        // follows the new one (UX baseline gap 8e)
        if !(structure.del_dims.is_empty()
            && structure.move_dims.is_empty()
            && structure.edit_dims.is_empty())
        {
            if let Some((_, d)) = streams
                .iter_mut()
                .find(|(n, _)| n.trim_start_matches('/') == "Dimensions6/Data")
            {
                *d = drop_dimension_records(
                    d,
                    &structure.del_dims,
                    &structure.move_dims,
                    &structure.edit_dims,
                )?;
                stats.streams.push("Dimensions6/Data".into());
                stats.patched += structure.move_dims.len() + structure.edit_dims.len();
            }
        }
        // added dimensions: one Dimensions6 record each, appended (streams created when absent)
        if !structure.add_dims.is_empty() || !structure.del_dims.is_empty() {
            let have = streams
                .iter()
                .find(|(n, _)| n.trim_start_matches('/') == "Dimensions6/Data")
                .map_or(0, |(_, d)| dimension_frames(d));
            let mut add = Vec::new();
            for (j, k) in structure.add_dims.iter().enumerate() {
                let mut rec = edited
                    .dimension_record(*k)
                    .expect("checked in plan")
                    .to_vec();
                if let Some(d) = structure.add_dims_shift.get(k) {
                    shift_dimension_kv(&mut rec, *d);
                }
                add.extend_from_slice(&new_dimension_record(&rec, have + j)?);
            }
            match streams
                .iter_mut()
                .find(|(n, _)| n.trim_start_matches('/') == "Dimensions6/Data")
            {
                Some((_, d)) => d.extend_from_slice(&add),
                None => streams.push(("/Dimensions6/Data".into(), add)),
            }
            let n = (have + structure.add_dims.len()) as u32;
            match streams
                .iter_mut()
                .find(|(n, _)| n.trim_start_matches('/') == "Dimensions6/Header")
            {
                Some((_, d)) if d.len() >= 4 => d[0..4].copy_from_slice(&n.to_le_bytes()),
                Some((_, d)) => *d = n.to_le_bytes().to_vec(),
                None => streams.push(("/Dimensions6/Header".into(), n.to_le_bytes().to_vec())),
            }
            stats.streams.push("Dimensions6/Data".into());
        }
        if !structure.del_polys.is_empty() {
            drop_polygons(&mut streams, &structure.del_polys, &mut stats);
            stats.deleted += structure.del_polys.len();
        }
        if !structure.add_pads.is_empty() {
            added_pad_side_records(&mut streams, &structure.add_pads, edited)?;
        }
        if !clones.is_empty() {
            clone_side_records(&mut streams, &clones, &orig, edited, &map)?;
            // the copies' own parameter lists as the board has them (Q-054 phase 6: a component the update adds
            // carries the parameters of its sheet component, not the template's)
            let want: std::collections::BTreeMap<usize, crate::pcbwrite_params::Wanted> = clones
                .iter()
                .filter_map(|c| {
                    let cm = edited.component(c.id)?;
                    Some((
                        c.index,
                        crate::pcbwrite_params::Wanted {
                            uid: Some(&c.uid),
                            designator: &cm.designator,
                            list: cm.user_parameters.as_deref()?,
                        },
                    ))
                })
                .collect();
            crate::pcbwrite_params::write_parameters(&mut streams, &want)?;
            // the pads of library footprints have no entry of the file to copy: one like an added free pad's
            let donor_pads: Vec<tr_model::PadId> = clones
                .iter()
                .flat_map(|c| c.parts.iter())
                .filter(|(rec, ix, _)| *rec == Rec::Pads && *ix >= DONOR_BASE)
                .map(|(_, _, id)| tr_model::PadId(id.0))
                .collect();
            if !donor_pads.is_empty() {
                added_pad_side_records(&mut streams, &donor_pads, edited)?;
            }
            stats.added += clones
                .iter()
                .map(|c| 1 + c.parts.len() + c.own_texts.len())
                .sum::<usize>();
        }
        renumber_side_streams(&mut streams, &structure, &mut stats)?;
    }
    // SmartUnions (type 9 parametric rectangles): RefEDA rebuilds the members from the union on load, so an edited member
    // must either move the union (pure translation of all members) or leave it (docs/smartunion.md)
    let fixes = crate::smartunion::plan_union_fixes(&orig, edited);
    let detached: std::collections::HashSet<u32> = fixes
        .iter()
        .filter(|(_, f)| **f == crate::smartunion::UnionFix::Detach)
        .map(|(i, _)| *i)
        .collect();
    if !fixes.is_empty() {
        let mut n_unions = None;
        for (name, data) in streams.iter_mut() {
            let key = name.trim_start_matches('/');
            let off = match key {
                "SmartUnions/Data" => {
                    let (d, n) = crate::smartunion::rewrite_unions_stream(data, &fixes);
                    *data = d;
                    n_unions = Some(n);
                    stats.streams.push(key.to_string());
                    continue;
                }
                "Tracks6/Data" => crate::smartunion::TRACK_UNION_OFFSET,
                "Arcs6/Data" => crate::smartunion::ARC_UNION_OFFSET,
                _ => continue,
            };
            if !detached.is_empty() {
                stats.patched += crate::smartunion::zero_union_indices(data, off, &detached);
                if !stats.streams.iter().any(|s| s == key) {
                    stats.streams.push(key.to_string());
                }
            }
        }
        if let Some(n) = n_unions {
            if let Some((_, h)) = streams
                .iter_mut()
                .find(|(nm, _)| nm.trim_start_matches('/') == "SmartUnions/Header")
            {
                if h.len() >= 4 {
                    h[..4].copy_from_slice(&n.to_le_bytes());
                }
            }
        }
    }
    // what a re-read must show: detached members and added records carry union index 0
    let expected_board;
    let edited: &Board = if detached.is_empty()
        && edited
            .tracks()
            .iter()
            .all(|t| t.union_index == 0 || orig.tracks().get(t.id).is_some())
        && edited
            .arcs()
            .iter()
            .all(|a| a.union_index == 0 || orig.arcs().get(a.id).is_some())
    {
        edited
    } else {
        let mut b = BoardBuilder::from_board(edited.clone());
        let tids: Vec<_> = edited.tracks().iter().map(|t| t.id).collect();
        for id in tids {
            let added = orig.tracks().get(id).is_none();
            if let Some(t) = b.track_mut(id) {
                if added || detached.contains(&t.union_index) {
                    t.union_index = 0;
                }
            }
        }
        let aids: Vec<_> = edited.arcs().iter().map(|a| a.id).collect();
        for id in aids {
            let added = orig.arcs().get(id).is_none();
            if let Some(a) = b.arc_mut(id) {
                if added || detached.contains(&a.union_index) {
                    a.union_index = 0;
                }
            }
        }
        expected_board = b.build();
        &expected_board
    };
    let expected_unions = crate::smartunion::fixed_unions(orig.smart_unions(), &fixes);
    let rules_structural = stats.added + stats.deleted;
    patch_rules(&mut streams, &orig, edited, &map, &mut stats)?;
    let rules_structural = stats.added + stats.deleted != rules_structural;
    patch_drc_options(&mut streams, &orig, edited, &mut stats)?;
    patch_grids(&mut streams, &orig, edited, &mut stats)?;
    patch_outline(&mut streams, &orig, edited, &mut stats)?;
    let polys = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "Polygons6/Data");
    if let Some((_, d)) = polys {
        if write_restore_nets(d, &structure.add_polys, &orig, edited)? > 0 {
            stats.streams.push("Polygons6/Data".into());
        }
    }
    if crate::pcbwrite_origin::patch_origin(&mut streams, &orig, edited)? {
        stats.patched += 1;
        stats.streams.push("Board6/Data".into());
    }
    stats.streams.sort();
    let tmp = crate::temp::Temp::beside(path, "PcbDoc")?;
    crate::records::write_compound_like(tmp.path(), Some(template), &streams)?;
    // self-check: what was written must read back as the edited board
    let back = std::fs::read(tmp.path())?;
    let (rb, _) = read_pcbdoc_bytes(edited.name(), &back)?;
    // Q-318: the free regions written at the end of both region streams – added and replaced (Q-053) ones, in
    // object id order like every appended record – read back after every region kept in place; a replaced region
    // that was not the last one moves there in the expected board too
    let reordered;
    let expect: &Board = if !structure.add_free_regions.is_empty() {
        let mut b = BoardBuilder::from_board(edited.clone());
        let mut appended = structure.add_free_regions.clone();
        appended.sort_unstable_by_key(|id| id.0);
        for id in &appended {
            let Some(mut r) = edited.region(*id).cloned() else {
                continue;
            };
            // `region_rings` turns every ring; RefEDA's own cut-out records run counter-clockwise (Q-224)
            r.shape.outer = r.shape.outer.cw();
            (r.shape.holes.iter_mut()).for_each(|h| *h = h.ccw());
            b.remove(*id);
            let n = b.add_region(r.layer, r.shape.clone(), r.kind, r.net);
            if let Some(x) = b.region_mut(n) {
                *x = tr_model::Region { id: n, ..r };
            }
        }
        reordered = b.build();
        &reordered
    } else {
        edited
    };
    let diff = if structure.is_empty()
        && !rules_structural
        && new_nets.is_empty()
        && classes_added == 0
        && removed == 0
    {
        board_difference(&rb, expect)
    } else {
        board_difference_by_value(&rb, expect)
    }
    .or_else(|| {
        let names = |b: &Board| b.nets().iter().map(|n| n.name.clone()).collect::<Vec<_>>();
        (names(&rb) != names(edited)).then(|| "nets differ after the write".to_string())
    })
    .or_else(|| {
        // Q-093: the Hide Connections switch of every net
        let hidden = |b: &Board| {
            b.nets()
                .iter()
                .filter(|n| n.hide_connections)
                .map(|n| n.name.clone())
                .collect::<Vec<_>>()
        };
        (hidden(&rb) != hidden(edited)).then(|| {
            format!(
                "hidden connection lines: {:?} vs {:?}",
                hidden(&rb),
                hidden(edited)
            )
        })
    })
    .or_else(|| {
        // Q-102: the Remove Loops switch of every net
        let kept = |b: &Board| {
            b.nets()
                .iter()
                .filter(|n| n.keep_loops)
                .map(|n| n.name.clone())
                .collect::<Vec<_>>()
        };
        (kept(&rb) != kept(edited))
            .then(|| format!("loop removal off: {:?} vs {:?}", kept(&rb), kept(edited)))
    })
    .or_else(|| {
        (rb.component_classes() != edited.component_classes()).then(|| {
            format!(
                "component classes: {:?} vs {:?}",
                rb.component_classes(),
                edited.component_classes()
            )
        })
    })
    .or_else(|| {
        use crate::pcbwrite_nets::{net_class_rows, pair_class_rows, pair_rows};
        if net_class_rows(&rb) != net_class_rows(edited) {
            return Some(format!(
                "net classes: {:?} vs {:?}",
                net_class_rows(&rb),
                net_class_rows(edited)
            ));
        }
        if pair_rows(&rb) != pair_rows(edited) {
            return Some(format!(
                "differential pairs: {:?} vs {:?}",
                pair_rows(&rb),
                pair_rows(edited)
            ));
        }
        (pair_class_rows(&rb) != pair_class_rows(edited)).then(|| {
            format!(
                "differential pair classes: {:?} vs {:?}",
                pair_class_rows(&rb),
                pair_class_rows(edited)
            )
        })
    })
    .or_else(|| rules_difference(&rb, edited, &map))
    .or_else(|| crate::pcbwrite_origin::origin_difference(&rb, edited))
    .or_else(|| {
        (rb.drc_options() != edited.drc_options())
            .then(|| "Design Rule Checker options differ after the write".to_string())
    })
    .or_else(|| {
        // against the form the file holds (N-055: no whole-grid switch, polar grids without Cartesian fields,
        // GR<n> in priority order) – everything the file can store must come back exactly; untouched grids as read
        let want = crate::pcbgrid::stored_grids(edited.grids());
        (rb.grids() != edited.grids() && rb.grids() != want.as_slice())
            .then(|| format!("grids: {:?} vs {:?}", rb.grids(), want))
    })
    .or_else(|| {
        let want = crate::pcbgrid::stored_guides(edited.guides());
        (rb.guides() != edited.guides() && rb.guides() != want.as_slice())
            .then(|| format!("snap guides: {:?} vs {:?}", rb.guides(), want))
    })
    .or_else(|| {
        (rb.outline() != edited.outline())
            .then(|| format!("board shape: {:?} vs {:?}", rb.outline(), edited.outline()))
    })
    .or_else(|| {
        (rb.smart_unions() != expected_unions.as_slice()).then(|| {
            format!(
                "SmartUnions: {:?} vs {:?}",
                rb.smart_unions(),
                expected_unions
            )
        })
    });
    if let Some(diff) = diff {
        return Err(err(format!(
            "writer self-check failed, file not replaced: {}",
            diff.chars().take(4000).collect::<String>()
        )));
    }
    tmp.replace(path)?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Q-148: the first key of a property list may stand without a leading bar (3D bodies of library footprints
    /// start with `V7_LAYER=…`); a key that only ends like the wanted one is not taken for it.
    #[test]
    fn set_key_finds_a_first_key_without_a_leading_bar() {
        let mut t = b"V7_LAYER=MECHANICAL13|NAME= |LAYER=X\0".to_vec();
        set_key(&mut t, "V7_LAYER", |v| {
            assert_eq!(v, "MECHANICAL13");
            "MECHANICAL14".into()
        })
        .unwrap();
        assert_eq!(t, b"V7_LAYER=MECHANICAL14|NAME= |LAYER=X\0");
        set_key(&mut t, "LAYER", |_| "Y".into()).unwrap();
        assert_eq!(t, b"V7_LAYER=MECHANICAL14|NAME= |LAYER=Y\0");
        let mut t = b"V7_LAYER=TOP|KIND=0".to_vec();
        assert!(set_key(&mut t, "LAYER", |_| "Y".into()).is_err());
        let mut t = b"|A=1|B=2".to_vec();
        set_key(&mut t, "A", |_| "10".into()).unwrap();
        assert_eq!(t, b"|A=10|B=2");
        // a body record whose list starts with the key, mirrored to the other side: the key follows
        let props = b"V7_LAYER=MECHANICAL13|NAME= |KIND=0";
        let mut r = vec![12u8, 0, 0, 0, 0];
        r.extend([0u8; 18]);
        r.extend((props.len() as u32).to_le_bytes());
        r.extend(props);
        r.extend(0u32.to_le_bytes());
        refresh_len(&mut r, Framing::Bin);
        let xf = Xf {
            mirror: Some(0),
            ..Xf::shift(Point::ORIGIN)
        };
        xf_record_with_props(&mut r, &xf, false, false, (69, 70)).unwrap();
        assert!(String::from_utf8_lossy(&r).contains("V7_LAYER=MECHANICAL14|NAME"));
    }
    /// A board with more than one board region (rigid-flex) keeps its shape: nothing is rewritten, the save says why.
    #[test]
    fn patch_outline_refuses_two_board_regions_and_needs_a_change() {
        use tr_model::Contour;
        let sq = |d: i64| {
            Contour::from_points([
                Point::new(0, 0),
                Point::new(d, 0),
                Point::new(d, d),
                Point::new(0, d),
            ])
        };
        let board = |c: Contour| {
            let mut b = BoardBuilder::new(2, 1);
            b.outline(c);
            b.build()
        };
        let (a, e) = (board(sq(254_000_000)), board(sq(508_000_000)));
        let region = {
            let mut body = vec![0u8; 18];
            let props = b"OBJECTKIND=BoardRegion|ARCRESOLUTION=0.5mil\0";
            body.extend((props.len() as u32).to_le_bytes());
            body.extend(props);
            body.extend(4u32.to_le_bytes());
            body.extend([0u8; 64]);
            let mut r = vec![11u8];
            r.extend((body.len() as u32).to_le_bytes());
            r.extend(body);
            r
        };
        let board6 = {
            let t = b"|ORIGINX=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1mil|VY1=0mil|SHELVED=FALSE\0";
            let mut r = (t.len() as u32).to_le_bytes().to_vec();
            r.extend(t);
            r
        };
        let two = [region.clone(), region.clone()].concat();
        let mut streams = vec![
            ("/Board6/Data".to_string(), board6.clone()),
            ("/BoardRegions/Data".to_string(), two.clone()),
        ];
        let mut stats = PcbWriteStats::default();
        // no change: nothing is touched, not even looked at
        patch_outline(&mut streams, &a, &a, &mut stats).unwrap();
        assert!(stats.streams.is_empty());
        let e2 = patch_outline(&mut streams, &a, &e, &mut stats).unwrap_err();
        assert!(format!("{e2:?}").contains("2 board regions"), "{e2:?}");
        assert_eq!(streams[0].1, board6, "the board record was not rewritten");
        assert_eq!(streams[1].1, two);
        // one region: both are rewritten, the keys around the series stay in place
        let mut streams = vec![
            ("/Board6/Data".to_string(), board6),
            ("/BoardRegions/Data".to_string(), region),
        ];
        patch_outline(&mut streams, &a, &e, &mut stats).unwrap();
        let t = String::from_utf8_lossy(&streams[0].1[4..]).to_string();
        assert!(
            t.starts_with("|ORIGINX=0mil|KIND0=0|VX0=0mil|VY0=0mil|"),
            "{t}"
        );
        assert!(t.contains("|VX1=200mil|") && t.contains("|KIND4=0|"), "{t}");
        assert!(
            t.trim_end_matches('\0').ends_with("|R4=0mil|SHELVED=FALSE"),
            "{t}"
        );
        assert_eq!(stats.streams, vec!["Board6/Data", "BoardRegions/Data"]);
    }
    #[test]
    fn new_fill_record_carries_its_hole_count() {
        use tr_model::{Contour, Shape};
        let sq = |x: i64, y: i64, d: i64| {
            Contour::from_points([
                Point::new(x, y),
                Point::new(x + d, y),
                Point::new(x + d, y + d),
                Point::new(x, y + d),
            ])
        };
        let sh = Shape {
            outer: sq(0, 0, tr_model::mil(100.0)),
            holes: vec![
                sq(
                    tr_model::mil(10.0),
                    tr_model::mil(10.0),
                    tr_model::mil(10.0),
                ),
                sq(
                    tr_model::mil(50.0),
                    tr_model::mil(50.0),
                    tr_model::mil(10.0),
                ),
            ],
        };
        // template: a fill record whose head says 0x43 holes
        let mut tpl = vec![11u8, 0, 0, 0, 0];
        let mut head = vec![0u8; 18];
        head[14] = 0x43;
        tpl.extend(head);
        let props = b"|V7_LAYER=TOP|SUBPOLYINDEX=0|\0".to_vec();
        tpl.extend((props.len() as u32).to_le_bytes());
        tpl.extend(props);
        for sb in [false, true] {
            let r = new_fill_record(&sh, &tpl, 3, 1, sb).unwrap();
            assert_eq!(
                u16::from_le_bytes([r[5 + 14], r[5 + 15]]),
                2,
                "shape based {sb}"
            );
        }
    }

    /// Q-043: an outline with arc edges in both directions is written as the vertex series the reader takes back
    /// unchanged; the closing vertex repeats the first one and carries no arc.
    #[test]
    fn outline_series_round_trips_arcs() {
        use tr_model::{ArcEdge, Contour, Vertex};
        let m = |x: f64, y: f64| Point::new(tr_model::mil(x), tr_model::mil(y));
        let c = Contour {
            vertices: vec![
                Vertex::line(m(0.0, 0.0)),
                // ccw quarter round the corner (300, 0)
                Vertex {
                    p: m(200.0, 0.0),
                    arc: Some(ArcEdge {
                        center: m(200.0, 100.0),
                        ccw: true,
                    }),
                },
                Vertex::line(m(300.0, 100.0)),
                // cw notch into the top edge
                Vertex {
                    p: m(300.0, 300.0),
                    arc: Some(ArcEdge {
                        center: m(200.0, 300.0),
                        ccw: true,
                    }),
                },
                Vertex {
                    p: m(100.0, 300.0),
                    arc: Some(ArcEdge {
                        center: m(50.0, 300.0),
                        ccw: false,
                    }),
                },
                Vertex::line(m(0.0, 300.0)),
            ],
        };
        let t = outline_series(&c).unwrap();
        assert!(t.contains("|KIND0=0|VX0=0mil|VY0=0mil|CX0=0mil|CY0=0mil|SA0= 0.00000000000000E+0000|EA0= 0.00000000000000E+0000|R0=0mil"), "{t}");
        assert!(t.contains("|KIND1=1|VX1=200mil|VY1=0mil|CX1=200mil|CY1=100mil|SA1= 2.70000000000000E+0002|EA1= 0.00000000000000E+0000|R1=100mil"), "{t}");
        // the clockwise edge is stored the other way round – counter-clockwise from its END: 180° … 0°
        assert!(t.contains("|KIND4=1|VX4=100mil|VY4=300mil|CX4=50mil|CY4=300mil|SA4= 1.80000000000000E+0002|EA4= 0.00000000000000E+0000|R4=50mil"), "{t}");
        assert!(t.ends_with("|KIND6=0|VX6=0mil|VY6=0mil|CX6=0mil|CY6=0mil|SA6= 0.00000000000000E+0000|EA6= 0.00000000000000E+0000|R6=0mil"), "{t}");
        let back = crate::pcbdoc::outline_from(&crate::records::parse_props(t.as_bytes()));
        assert_eq!(back, c);
        // off the file grid: refused, never rounded silently
        let mut off = c.clone();
        off.vertices[1].arc = Some(ArcEdge {
            center: Point::new(tr_model::mil(200.0) + 1, tr_model::mil(100.0)),
            ccw: true,
        });
        assert!(outline_series(&off).is_err());
        assert_eq!(outline_series(&Contour::default()).unwrap(), "");
    }

    #[test]
    fn number_formats_match_the_file() {
        assert_eq!(rot_text(0.0), " 0.00000000000000E+0000");
        assert_eq!(rot_text(90.0), " 9.00000000000000E+0001");
        assert_eq!(rot_text(270.0), " 2.70000000000000E+0002");
        assert_eq!(rot_text(12.5), " 1.25000000000000E+0001");
        assert_eq!(mil_text(tr_model::mil(2555.0)), "2555mil");
        assert_eq!(
            mil_text(crate::pcbdoc::length("3947.3228mil")),
            "3947.3228mil"
        );
        assert_eq!(mil_text(-crate::pcbdoc::length("0.5mil")), "-0.5mil");
    }
}
