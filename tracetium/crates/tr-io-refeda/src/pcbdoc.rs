//! PcbDoc reader (R1 v0) → [`tr_model::Board`]. OLE compound file with one storage per object kind
//! (`Tracks6/Data`, `Pads6/Data`, …). Clean room: every offset below was checked against the corpus (values that must
//! be plausible – widths, drills, 0°/90°/360° angles, net indices – and cross-checks such as via spans).
//!
//! Text streams (`Board6`, `Nets6`, `Classes6`, `DifferentialPairs6`, `Components6`, `Polygons6`): records of u32 length + `|K=V|` text;
//! lengths with unit suffix ("12.5mil"). Binary streams: u8 record type + u32 length + body; the common primitive head is
//! `layer u8 | flags u16 | net u16 | polygon u16 | component u16 | 4 bytes`, coordinates i32 in 1/10000 mil.

use crate::records::parse_props;
use std::collections::HashMap;
use std::io::Read;
use tr_model::layer::{CopperKind, DielectricKind, Layer, Side, StackEntry, Stackup};
use tr_model::pcb::*;
use tr_model::sch::Props;
use tr_model::shape::{ArcEdge, Contour, Shape, Vertex};
use tr_model::units::{from_refeda, mil, to_refeda, Coord, Point};
use tr_model::{Board, BoardBuilder, ComponentId, NetId};

/// Statistics of one read (counts per kind, skipped records) – for oracle tests and the Messages panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PcbReadStats {
    pub tracks: usize,
    pub arcs: usize,
    pub vias: usize,
    pub pads: usize,
    pub fills: usize,
    pub regions: usize,
    pub polygons: usize,
    pub components: usize,
    pub nets: usize,
    pub texts: usize,
    /// Component 3D bodies and embedded model records (since tr-model 0.3.0).
    pub bodies: usize,
    pub models: usize,
    /// Design rules read (tr-model 0.4.0).
    pub rules: usize,
    pub skipped: Vec<String>,
    /// Values the file does not state or that could not be used, one sentence each; no object is lost by them.
    pub notes: Vec<String>,
    /// Records of the `BoardRegions` stream (Q-043 spec §11a): 1 on an ordinary board (the board shape, flattened), more
    /// on a rigid-flex board – there the board shape commands are disabled; 0 = the file has no such stream.
    pub board_regions: usize,
    /// The file has no Design Rule Checker options record (a board made by Add New before Q-114): the board got the
    /// default record ([`crate::sample::drc_options_record`]); the writer adds the section once the options change.
    pub drc_options_default: bool,
}

fn stream(comp: &mut cfb::CompoundFile<std::io::Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let mut s = comp.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

/// The settings of a polygon pour from its `Polygons6` record.
fn pour_settings(p: &Props) -> PourSettings {
    PourSettings {
        fill: match p.get("HATCHSTYLE").unwrap_or("Solid") {
            "Solid" => PourFill::Solid,
            "None" => PourFill::None,
            // spellings seen in the corpus: "Solid", "45Degree" (Q-043 spec §11a); "Horizontal" / "Vertical" are
            // UNVERIFIED spellings (Q-099, read only – never written); any other hatch = 90°
            style => PourFill::Hatched {
                track_width: length(p.get("TRACKWIDTH").unwrap_or("8mil")),
                grid: length(p.get("GRIDSIZE").unwrap_or("20mil")),
                hatch_45: style == "45Degree",
                lines: if style.eq_ignore_ascii_case("Horizontal") {
                    tr_model::HatchLines::Horizontal
                } else if style.eq_ignore_ascii_case("Vertical") {
                    tr_model::HatchLines::Vertical
                } else {
                    tr_model::HatchLines::Both
                },
            },
        },
        priority: p.get_i64("POURINDEX").unwrap_or(0).max(0) as u32,
        pour_over_same_net: p.flag("POUROVER"),
        remove_dead_copper: p.flag("REMOVEDEAD"),
        min_island_area: if p.flag("REMOVEISLANDSBYAREA") {
            float(p.get("AREATHRESHOLD")) * 254.0 * 254.0
        } else {
            0.0
        },
        min_neck: if p.flag("REMOVENECKS") {
            length(p.get("NECKWIDTHTHRESHOLD").unwrap_or("0"))
        } else {
            0
        },
        arc_tolerance: length(p.get("ARCRESOLUTION").unwrap_or("0.5mil")),
        connect: None,
        clearance: None,
        outline_width: length(p.get("TRACKWIDTH").unwrap_or("8mil")),
        // measured: POUROVERSTYLE 0 / 1 / 2 with POUROVER FALSE / TRUE / FALSE; 0 = "Don't Pour Over Same Net Objects"
        clear_same_net_pours: !p.flag("POUROVER") && p.get("POUROVERSTYLE") == Some("0"),
        // corpus: the key is `TRUE` or absent (Q-099 spec §2)
        neck_from_rule: p.flag("NECKWIDTHFROMRULE"),
    }
}

fn text_records(data: &[u8]) -> Vec<Props> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        let n = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let end = (i + 4 + n).min(data.len());
        out.push(parse_props(&data[i + 4..end]));
        i = end;
    }
    out
}

/// The outer ring of a `ShapeBasedRegions6` record body (`head 18 | u32 pl | props | u32 n | (n + 1) × 37 B`):
/// vertex = `u8 is-arc | i32 x, y, cx, cy | i32 radius | f64 start, f64 end` (corpus, Q-109); an arc runs from its
/// vertex to the next one, `start` → `end` counter-clockwise – the traversal is clockwise when the vertex sits at
/// `end`. `None` when the record does not hold a well-formed ring.
pub(crate) fn shape_based_outer(r: &[u8]) -> Option<Contour> {
    let pl = usize::try_from(i32_at(r, 18)).ok()?;
    let o = 22 + pl;
    let n = usize::try_from(i32_at(r, o)).ok()?;
    if n < 2 || r.len() < o + 4 + (n + 1) * 37 {
        return None;
    }
    let mut vs = Vec::with_capacity(n);
    for k in 0..n {
        let v = o + 4 + k * 37;
        let p = Point::new(
            from_refeda(i32_at(r, v + 1) as i64),
            from_refeda(i32_at(r, v + 5) as i64),
        );
        let arc = (r[v] != 0).then(|| {
            let c = Point::new(
                from_refeda(i32_at(r, v + 9) as i64),
                from_refeda(i32_at(r, v + 13) as i64),
            );
            let (sa, ea) = (f64_at(r, v + 21), f64_at(r, v + 29));
            let at = ((p.y - c.y) as f64).atan2((p.x - c.x) as f64).to_degrees();
            let off = |a: f64| {
                let d = (at - a).rem_euclid(360.0);
                d.min(360.0 - d)
            };
            tr_model::ArcEdge {
                center: c,
                ccw: off(sa) <= off(ea),
            }
        });
        vs.push(tr_model::Vertex { p, arc });
    }
    Some(Contour { vertices: vs })
}

fn bin_records(data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 5 <= data.len() {
        let t = data[i];
        let n = u32::from_le_bytes([data[i + 1], data[i + 2], data[i + 3], data[i + 4]]) as usize;
        let end = (i + 5 + n).min(data.len());
        out.push((t, &data[i + 5..end]));
        i = end;
    }
    out
}

/// Do the records of [`bin_records`] fill the stream? A last one that is cut off, also within its first 5 bytes, does
/// not.
pub(crate) fn records_whole(data: &[u8]) -> bool {
    let mut at = 0usize;
    while let Some(n) = data.get(at..).and_then(|d| d.get(1..5)) {
        let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
        at = at.saturating_add(5).saturating_add(n);
    }
    at == data.len()
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2)
        .map(|x| u16::from_le_bytes([x[0], x[1]]))
        .unwrap_or(0xffff)
}
fn i32_at(b: &[u8], o: usize) -> i32 {
    b.get(o..o + 4)
        .map(|x| i32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        .unwrap_or(0)
}
fn f64_at(b: &[u8], o: usize) -> f64 {
    b.get(o..o + 8)
        .map(|x| f64::from_le_bytes(x.try_into().unwrap()))
        .unwrap_or(0.0)
}
fn c(b: &[u8], o: usize) -> Coord {
    from_refeda(i32_at(b, o) as i64)
}
/// Q-183: a RefEDA length stored as a float (1e-4 mil) → internal units, or `None` when it is not finite or lies
/// outside the 32-bit range every integer coordinate of the format uses (a damaged file must not overflow).
fn refeda_f64(v: f64) -> Option<Coord> {
    let r = v.round();
    (r.is_finite() && r.abs() <= i32::MAX as f64).then(|| from_refeda(r as i64))
}

/// `WideStrings6/Data`: repeated `u32 index | u32 byte length | UTF-16LE text incl. a NUL terminator`. An empty string is
/// stored as length 2 with NO payload (one entry on the corpus; every corpus stream parses to consecutive indices 0..n with
/// this rule). The index is the one a Texts6 record carries at geometry byte 115.
pub(crate) fn wide_strings(data: &[u8]) -> std::collections::HashMap<u32, String> {
    let mut out = std::collections::HashMap::new();
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let ix = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let mut n =
            u32::from_le_bytes([data[i + 4], data[i + 5], data[i + 6], data[i + 7]]) as usize;
        if n == 2 {
            n = 0;
        }
        let end = (i + 8 + n).min(data.len());
        let units: Vec<u16> = data[i + 8..end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        out.insert(ix, String::from_utf16_lossy(&units));
        i = end;
    }
    out
}

/// Font and inversion of a Texts6 geometry block (format notes: docs/format-notes/pcb_texts6.md, derived from the corpus
/// and RefEDA's own Gerber output – clean room):
/// byte 43 = 1 TrueType (0 = stroke font; the name field then holds the default "Arial"), 44 bold, 45 italic,
/// 46..110 font name (UTF-16LE, NUL padded, 32 units), 110 inverted, 111 i32 inverted border (RefEDA units).
/// Barcode texts: no corpus instance – their marker is not decoded (they arrive as stroke / TrueType).
pub(crate) fn text_style(g: &[u8]) -> (Font, Option<(Coord, Coord)>) {
    let font = if g.get(43).copied() == Some(1) && g.len() >= 110 {
        let units: Vec<u16> = g[46..110]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        Font::TrueType {
            name: String::from_utf16_lossy(&units),
            bold: g.get(44).copied() == Some(1),
            italic: g.get(45).copied() == Some(1),
        }
    } else {
        Font::Stroke
    };
    let inverted = if g.get(110).copied() == Some(1) {
        let b = c(g, 111);
        Some((b, b))
    } else {
        None
    };
    (font, inverted)
}

/// Drill symbols: `DRILLSYMBOLSIZE` of Board6 + one `HOLEMARK` per tool from the `DrillManager` stream
/// (u32 0xFFFFFFFF, u32 record count, then per tool a length-prefixed `|K=V|` record and binary data).
fn drill_symbols(board_p: &Props, dm: Option<&[u8]>) -> tr_model::DrillSymbols {
    let size = board_p.get("DRILLSYMBOLSIZE").map(length).unwrap_or(0);
    let mut marks = Vec::new();
    if let Some(d) = dm {
        // each tool record = u32 length + `|HOLEMARK=…|` text, followed by binary data of its own (u32 count + values)
        // – find the records by their first key and read the length in front of it
        let key = b"|HOLEMARK=";
        let mut recs = Vec::new();
        let mut i = 4;
        while i + key.len() <= d.len() {
            if &d[i..i + key.len()] == key {
                let n = u32::from_le_bytes([d[i - 4], d[i - 3], d[i - 2], d[i - 1]]) as usize;
                let end = (i + n).min(d.len());
                recs.push(parse_props(&d[i..end]));
                i = end;
            } else {
                i += 1;
            }
        }
        for p in recs {
            let (Some(m), Some(t)) = (p.get("HOLEMARK"), p.get("TOOLSIZE")) else {
                continue;
            };
            let Ok(mark) = m.trim().parse::<u32>() else {
                continue;
            };
            let slot = p.get("HOLETYPE").map(str::trim) == Some("2");
            marks.push(tr_model::DrillMark {
                size: length(t),
                length: if slot {
                    p.get("TOOLLENGTH").map(length).unwrap_or(0)
                } else {
                    0
                },
                plated: p
                    .get("PLATED")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("true")),
                mark,
            });
        }
    }
    tr_model::DrillSymbols { size, marks }
}

/// "12.5mil" / "0.3mm" / "1234" (1e-4 mil) → internal units.
pub fn length(s: &str) -> Coord {
    let t = s.trim();
    if let Some(v) = t.strip_suffix("mil") {
        mil(v.trim().parse().unwrap_or(0.0))
    } else if let Some(v) = t.strip_suffix("mm") {
        tr_model::mm(v.trim().parse().unwrap_or(0.0))
    } else {
        t.parse::<f64>().ok().and_then(refeda_f64).unwrap_or(0)
    }
}

fn float(s: Option<&str>) -> f64 {
    s.and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

/// Layer number of the file → model layer; `copper` maps file copper ids (1, 2..31, 32, 39..54) to stack indices.
pub(crate) fn layer_of(id: u8, copper: &HashMap<u8, u8>) -> Option<Layer> {
    if let Some(i) = copper.get(&id) {
        return Some(Layer::Copper(*i));
    }
    Some(match id {
        33 => Layer::Overlay(Side::Top),
        34 => Layer::Overlay(Side::Bottom),
        35 => Layer::Paste(Side::Top),
        36 => Layer::Paste(Side::Bottom),
        37 => Layer::SolderMask(Side::Top),
        38 => Layer::SolderMask(Side::Bottom),
        55 => Layer::DrillGuide,
        56 => Layer::KeepOut,
        57..=72 => Layer::Mechanical((id - 56) as u16),
        73 => Layer::DrillDrawing,
        74 => Layer::MultiLayer,
        _ => return None,
    })
}

/// Mechanical layers beyond 16 share the legacy layer byte 72 (Mechanical 16); the record's extended ("V7") layer code
/// at body offset `v7` (tracks 41, arcs 52, fills 42, text geometry 226 – corpus) names the real one
/// (0x0102_00nn = Mechanical nn). Only that case is taken from the code (oracle R20261102T1725).
fn mech_beyond_16(r: &[u8], v7: usize, layer: Layer) -> Layer {
    if layer != Layer::Mechanical(16) {
        return layer;
    }
    match r
        .get(v7..v7 + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    {
        Some(c) if c >> 16 == 0x0102 && (c & 0xFFFF) > 16 => Layer::Mechanical((c & 0xFFFF) as u16),
        _ => layer,
    }
}

/// File layer id of a model layer (inverse of the reader's mapping; since R3 writer v1).
pub fn layer_id(l: Layer, copper: &HashMap<u8, u8>) -> Option<u8> {
    match l {
        Layer::Copper(i) => copper.iter().find(|(_, v)| **v == i).map(|(k, _)| *k),
        Layer::Overlay(Side::Top) => Some(33),
        Layer::Overlay(Side::Bottom) => Some(34),
        Layer::Paste(Side::Top) => Some(35),
        Layer::Paste(Side::Bottom) => Some(36),
        Layer::SolderMask(Side::Top) => Some(37),
        Layer::SolderMask(Side::Bottom) => Some(38),
        Layer::DrillGuide => Some(55),
        Layer::KeepOut => Some(56),
        Layer::Mechanical(k) if (1..=16).contains(&k) => Some(56 + k as u8),
        Layer::DrillDrawing => Some(73),
        Layer::MultiLayer => Some(74),
        _ => None,
    }
}

fn layer_by_name(name: &str, copper: &HashMap<u8, u8>) -> Option<Layer> {
    let n = name.trim().to_ascii_uppercase();
    let id: u8 = match n.as_str() {
        "TOP" => 1,
        "BOTTOM" => 32,
        "TOPOVERLAY" => 33,
        "BOTTOMOVERLAY" => 34,
        "TOPPASTE" => 35,
        "BOTTOMPASTE" => 36,
        "TOPSOLDER" => 37,
        "BOTTOMSOLDER" => 38,
        "DRILLGUIDE" => 55,
        "KEEPOUT" => 56,
        "DRILLDRAWING" => 73,
        "MULTILAYER" => 74,
        _ => {
            if let Some(k) = n.strip_prefix("MID") {
                1 + k.parse::<u8>().ok()?
            } else if let Some(k) = n.strip_prefix("PLANE") {
                38 + k.parse::<u8>().ok()?
            } else {
                56 + n.strip_prefix("MECHANICAL")?.parse::<u8>().ok()?
            }
        }
    };
    layer_of(id, copper)
}

/// Copper stack from the Board6 LAYERn NAME / NEXT chain (layer ids, top → bottom).
fn stack_from_board(p: &Props) -> (Stackup, HashMap<u8, u8>) {
    let mut chain: Vec<u8> = Vec::new();
    let mut cur = 1u8;
    for _ in 0..64 {
        chain.push(cur);
        let next = p.get_i64(&format!("LAYER{cur}NEXT")).unwrap_or(0);
        if next <= 0 || next > 82 || chain.contains(&(next as u8)) {
            break;
        }
        cur = next as u8;
    }
    if !chain.contains(&32) {
        chain.push(32);
    }
    let mut map = HashMap::new();
    let mut entries = Vec::new();
    let n = chain.len();
    for (i, id) in chain.iter().enumerate() {
        map.insert(*id, i as u8);
        let name = p.get(&format!("LAYER{id}NAME")).unwrap_or("").to_string();
        let plane = (39..=54).contains(id);
        entries.push(StackEntry::Copper {
            index: i as u8,
            name: if name.is_empty() {
                Layer::Copper(i as u8).default_name(n as u8)
            } else {
                name
            },
            kind: if plane {
                CopperKind::Plane
            } else {
                CopperKind::Signal
            },
            thickness: length(p.get(&format!("LAYER{id}COPTHICK")).unwrap_or("1.4mil")),
            plane_net: if plane {
                p.get(&format!("PLANE{}NETNAME", id - 38))
                    .map(str::to_string)
            } else {
                None
            },
        });
        if i + 1 < n {
            let dt = p.get_i64(&format!("LAYER{id}DIELTYPE")).unwrap_or(0);
            entries.push(StackEntry::Dielectric {
                name: format!("Dielectric {}", i + 1),
                kind: if dt == 1 {
                    DielectricKind::Core
                } else if dt == 2 {
                    DielectricKind::Prepreg
                } else {
                    DielectricKind::Other
                },
                thickness: length(p.get(&format!("LAYER{id}DIELHEIGHT")).unwrap_or("12.6mil")),
                dk: float(p.get(&format!("LAYER{id}DIELCONST"))).max(1.0),
                df: 0.0,
                material: p
                    .get(&format!("LAYER{id}DIELMATERIAL"))
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    // dielectric names + loss tangent from the V9 stack (V9_STACK_LAYERk_*, top → bottom; dielectric layer ids
    // 0x0104_xxxx): RefEDA's own ODB++ export names its dielectric layers after these (`Dielectric 2` on top of a
    // board whose stack numbers them 2, 3, 1 – oracle R20261103T2107); the Board6 LAYERn chain has neither
    let mut v9: Vec<(String, f64)> = Vec::new();
    for k in 0..256 {
        let Some(lid) = p.get_i64(&format!("V9_STACK_LAYER{k}_LAYERID")) else {
            continue;
        };
        if (0x0104_0000..0x0105_0000).contains(&lid) {
            v9.push((
                p.get(&format!("V9_STACK_LAYER{k}_NAME"))
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                float(p.get(&format!("V9_STACK_LAYER{k}_DIELLOSSTANGENT"))),
            ));
        }
    }
    let n_diel = entries
        .iter()
        .filter(|e| matches!(e, StackEntry::Dielectric { .. }))
        .count();
    if v9.len() == n_diel {
        let mut it = v9.into_iter();
        for e in &mut entries {
            if let StackEntry::Dielectric { name, df, .. } = e {
                let (nm, tan) = it.next().expect("same count");
                if !nm.is_empty() {
                    *name = nm;
                }
                if tan.is_finite() && tan > 0.0 {
                    *df = tan;
                }
            }
        }
    }
    // solder-mask coats: V9 stack entries on the Top / Bottom Solder layer ids (0x0103_000A / 0x0103_000B) with
    // dielectric type 3 – thickness DIELHEIGHT, material DIELMATERIAL (corpus: 1.2 mil SM-001 on 3 boards)
    let mut solder_mask: [Option<tr_model::MaskCoat>; 2] = [None, None];
    for k in 0..256 {
        let Some(lid) = p.get_i64(&format!("V9_STACK_LAYER{k}_LAYERID")) else {
            continue;
        };
        let side = match lid {
            0x0103_000A => 0,
            0x0103_000B => 1,
            _ => continue,
        };
        if p.get_i64(&format!("V9_STACK_LAYER{k}_DIELTYPE")) != Some(3) {
            continue;
        }
        let Some(h) = p.get(&format!("V9_STACK_LAYER{k}_DIELHEIGHT")) else {
            continue;
        };
        solder_mask[side] = Some(tr_model::MaskCoat {
            thickness: length(h),
            material: p
                .get(&format!("V9_STACK_LAYER{k}_DIELMATERIAL"))
                .unwrap_or("")
                .trim()
                .to_string(),
        });
    }
    let (mechanical, mechanical_pairs, mechanical_names) = mechanical_layers(p);
    let mechanical_kinds = mechanical_kinds(p);
    // plane pull-back: V9_CACHE_LAYERk_{LAYERID,PULLBACKDISTANCE}; plane layer ids 39..=54 ↔ V9 id 0x0101_0001 + (id − 39)
    let mut plane_pullback = std::collections::BTreeMap::new();
    for k in 0..512 {
        let Some(lid) = p.get_i64(&format!("V9_CACHE_LAYER{k}_LAYERID")) else {
            continue;
        };
        let Some(pb) = p.get(&format!("V9_CACHE_LAYER{k}_PULLBACKDISTANCE")) else {
            continue;
        };
        let legacy = lid - 0x0101_0001 + 39;
        if (39..=54).contains(&legacy) {
            if let Some(ix) = map.get(&(legacy as u8)) {
                plane_pullback.insert(*ix, length(pb));
            }
        }
    }
    (
        Stackup {
            entries,
            mechanical,
            plane_pullback,
            mechanical_pairs,
            mechanical_names,
            mechanical_kinds,
            solder_mask,
            finished_thickness: None,
        },
        map,
    )
}

type MechLayers = (
    Vec<(u16, String)>,
    Vec<(u16, u16)>,
    std::collections::BTreeMap<u16, String>,
);

/// Mechanical layers of the Board6 record: enabled ones with names (1–16 from `LAYER<56+k>NAME` /
/// `LAYER<56+k>MECHENABLED`; beyond 16 from the V9 layer tables `V9_STACK_LAYERk_*` / `V9_CACHE_LAYERk_*` with a
/// mechanical layer id `0x0102_00nn` – the `MECHENABLED` key there is UNVERIFIED), the layer pairs `MECHPAIRnL1` /
/// `MECHPAIRnL2` = `MECHANICALk`, and the names of the not enabled layers (needed for listed pair partners).
fn mechanical_layers(p: &Props) -> MechLayers {
    let truthy = |k: &str| {
        p.flag(k)
            || p.get(k)
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    };
    let mut enabled = std::collections::BTreeMap::new();
    let mut names = std::collections::BTreeMap::new();
    for m in 1..=16u16 {
        let id = 56 + m;
        // the PcbDoc writes TRUE / FALSE (upper case) – `flag` only knows T / True / 1, which left every
        // corpus board without mechanical layers (main R20261103T0608: mechanical Gerber X2 output)
        let name = p.get(&format!("LAYER{id}NAME")).unwrap_or("").to_string();
        if truthy(&format!("LAYER{id}MECHENABLED")) {
            enabled.insert(m, name);
        } else if !name.trim().is_empty() {
            names.insert(m, name);
        }
    }
    for table in ["V9_STACK", "V9_CACHE"] {
        for k in 0..1024 {
            let Some(lid) = p.get_i64(&format!("{table}_LAYER{k}_LAYERID")) else {
                continue;
            };
            if lid >> 16 != 0x0102 || (lid & 0xFFFF) <= 16 {
                continue;
            }
            let m = (lid & 0xFFFF) as u16;
            let name = p
                .get(&format!("{table}_LAYER{k}_NAME"))
                .unwrap_or("")
                .trim()
                .to_string();
            if truthy(&format!("{table}_LAYER{k}_MECHENABLED")) {
                names.remove(&m);
                let e = enabled.entry(m).or_insert_with(String::new);
                if e.is_empty() {
                    *e = name;
                }
            } else if !enabled.contains_key(&m) && !name.is_empty() {
                names.entry(m).or_insert(name);
            }
        }
    }
    let mech_no = |v: &str| {
        v.trim()
            .to_ascii_uppercase()
            .strip_prefix("MECHANICAL")
            .and_then(|n| n.parse::<u16>().ok())
    };
    let mut pairs = Vec::new();
    for n in 0..1024 {
        let (Some(a), Some(b)) = (
            p.get(&format!("MECHPAIR{n}L1")).and_then(mech_no),
            p.get(&format!("MECHPAIR{n}L2")).and_then(mech_no),
        ) else {
            continue;
        };
        if a != b && !pairs.contains(&(a, b)) {
            pairs.push((a, b));
        }
    }
    (enabled.into_iter().collect(), pairs, names)
}

/// Layer types of the mechanical layers (QUEUE Q-122): `LAYER<56+k>MECHKIND` for 1–16 and `V9_STACK_LAYERk_MECHKIND`
/// / `V9_CACHE_LAYERk_MECHKIND` with a mechanical layer id `0x0102_00nn` (corpus: `CourtyardTop`, `CourtyardBottom`,
/// `AssemblyTop`, `ComponentOutlineTop`, `ComponentCenterTop`, …). Empty values are left out.
fn mechanical_kinds(p: &Props) -> std::collections::BTreeMap<u16, String> {
    let mut out = std::collections::BTreeMap::new();
    for m in 1..=16u16 {
        if let Some(k) = p
            .get(&format!("LAYER{}MECHKIND", 56 + m))
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            out.insert(m, k.to_string());
        }
    }
    for table in ["V9_STACK", "V9_CACHE"] {
        for k in 0..1024 {
            let Some(lid) = p.get_i64(&format!("{table}_LAYER{k}_LAYERID")) else {
                continue;
            };
            if lid >> 16 != 0x0102 || (lid & 0xFFFF) == 0 {
                continue;
            }
            if let Some(kind) = p
                .get(&format!("{table}_LAYER{k}_MECHKIND"))
                .map(str::trim)
                .filter(|k| !k.is_empty())
            {
                out.entry((lid & 0xFFFF) as u16)
                    .or_insert_with(|| kind.to_string());
            }
        }
    }
    out
}

/// VX/VY/KIND/CX/CY/SA/EA/R vertex lists (board outline, polygon outlines).
pub(crate) fn outline_from(p: &Props) -> Contour {
    let mut v = Vec::new();
    for i in 0..100_000 {
        let Some(x) = p.get(&format!("VX{i}")) else {
            break;
        };
        let y = p.get(&format!("VY{i}")).unwrap_or("0");
        let kind = p.get_i64(&format!("KIND{i}")).unwrap_or(0);
        let pt = Point::new(length(x), length(y));
        let arc = if kind == 1 {
            let cx = length(p.get(&format!("CX{i}")).unwrap_or("0"));
            let cy = length(p.get(&format!("CY{i}")).unwrap_or("0"));
            let sa = float(p.get(&format!("SA{i}")));
            let ea = float(p.get(&format!("EA{i}")));
            // the arc leaves this vertex: CCW when the vertex sits at the start angle
            let center = Point::new(cx, cy);
            let r = length(p.get(&format!("R{i}")).unwrap_or("0")) as f64;
            let at_start = {
                let (s, co) = sa.to_radians().sin_cos();
                let sp = Point::new(cx + (r * co) as Coord, cy + (r * s) as Coord);
                tr_model::units::dist2(sp, pt)
            };
            let at_end = {
                let (s, co) = ea.to_radians().sin_cos();
                let ep = Point::new(cx + (r * co) as Coord, cy + (r * s) as Coord);
                tr_model::units::dist2(ep, pt)
            };
            Some(ArcEdge {
                center,
                ccw: at_start <= at_end,
            })
        } else {
            None
        };
        v.push(Vertex { p: pt, arc });
    }
    // closed lists repeat the first vertex at the end; RefEDA treats the LAST listed vertex as the closing one even
    // when it differs from the first (oracle R20261105T0308: a 4-vertex square without the repeat pours as a
    // triangle), so it is dropped either way
    if v.len() > 3 || (v.len() > 2 && v.first().map(|a| a.p) == v.last().map(|a| a.p)) {
        v.pop();
    }
    Contour { vertices: v }
}

/// The outer ring of a `BoardRegions` record (the form of a region record: head, properties, `u32 n`, n points of two
/// f64). Holes behind it are not read (reported by the caller): RefEDA stores a cut-out in `Regions6`. `None` when the
/// ring does not fit the record, has fewer than 3 corners or encloses no area.
fn board_region_ring(r: &[u8]) -> Option<Contour> {
    let count = |at: usize| -> Option<usize> {
        let b = r.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(b.try_into().ok()?)).ok()
    };
    let at = count(18)?.checked_add(22)?;
    let size = count(at)?.checked_mul(16)?;
    let ring = r.get(at + 4..(at + 4).checked_add(size)?)?;
    let points: Option<Vec<Point>> = ring
        .chunks_exact(16)
        .map(|p| {
            Some(Point::new(
                refeda_f64(f64_at(p, 0))?,
                refeda_f64(f64_at(p, 8))?,
            ))
        })
        .collect();
    let ring = Contour::from_points(points?);
    (ring.len() >= 3 && ring.signed_area2() != 0).then_some(ring)
}

/// Does the box around all the outlines measure more than `limit` in x or y?
fn wider_than(outlines: &[Contour], limit: Coord) -> bool {
    let points = || outlines.iter().flat_map(|c| &c.vertices).map(|v| v.p);
    let span = |of: fn(Point) -> Coord| {
        let (lo, hi) = (points().map(of).min(), points().map(of).max());
        hi.unwrap_or(0) - lo.unwrap_or(0)
    };
    span(|p| p.x).max(span(|p| p.y)) > limit
}

struct Head {
    layer: u8,
    flags: u16,
    net: u16,
    polygon: u16,
    component: u16,
}

fn head(b: &[u8]) -> Head {
    Head {
        layer: b.first().copied().unwrap_or(0),
        flags: u16_at(b, 1),
        net: u16_at(b, 3),
        polygon: u16_at(b, 5),
        component: u16_at(b, 7),
    }
}

/// Head flag bit that is SET on primitives which are not locked (see [`flags`]).
pub(crate) const PRIM_UNLOCKED: u16 = 0x0004;
/// Via / pad head flag bit: tented on the top side (only with a manual solder-mask mode; side proven for vias R20261105T0108).
pub(crate) const VIA_TENTED_TOP: u16 = 0x0020;
/// Via head flag bit: tented on the bottom side.
pub(crate) const VIA_TENTED_BOTTOM: u16 = 0x0040;
/// Pad mask / paste expansion at or below this value (internal units) = no opening.
pub(crate) const PAD_NO_OPENING: i32 = -999_989_999;

/// Pad paste / solder-mask expansion from the pad geometry block: `value` = i32 @86 (paste) / @90 (mask), `mode` =
/// byte @101 (paste) / @102 (mask) – 2 = manual value (census R20261104T1316 on the RefEDA ODB++ oracle board: every
/// pad with a stored non-zero value or the "no opening" value has mode 2), anything else = from the rules. A manual
/// value <= [`PAD_NO_OPENING`] = no opening; other manual values are kept as `Manual` – also 0 and negative ones that
/// shrink the opening to nothing: -2 mm on a large contact pad and -1000 mm on some small pads, where the
/// footprint's own paste-layer fills are the stencil windows (RefEDA writes no pad paste there, only the fills).
/// Tents a pad on the sides given (top / bottom). An SMD pad is tented when its own side is; a through-hole pad only when
/// both sides are (the model's pad mask has no side – one-sided tenting keeps the openings and is counted as skipped).
fn apply_pad_tenting(
    p: &mut tr_model::Pad,
    layer: u8,
    top: bool,
    bottom: bool,
    skipped: &mut Vec<String>,
) {
    let tented = match layer {
        74 => top && bottom,
        32 => bottom,
        _ => top,
    };
    if tented {
        p.solder_mask = tr_model::Expansion::None;
    } else if layer == 74 && (top || bottom) {
        skipped.push("through-hole pad tented on one side only (mask openings kept)".into());
    }
}

fn pad_expansion(value: i32, mode: u8) -> tr_model::Expansion {
    if value <= PAD_NO_OPENING {
        tr_model::Expansion::None
    } else if mode == 2 {
        tr_model::Expansion::Manual(from_refeda(value as i64))
    } else {
        tr_model::Expansion::FromRules
    }
}

/// Byte of the pad geometry block that switches a manual paste of a through-hole pad (bits [`PASTE_TOP`],
/// [`PASTE_BOTTOM`]) and says whether its value counts: bit 2 set or bit 1 clear, and bit 4 clear – else the value is
/// 0. Measured in the reference tool 26.10.1 for all values 0–31. With the paste from the rules the byte has no say.
pub(crate) const PAD_PASTE_SWITCH: usize = 185;
pub(crate) const PASTE_TOP: u8 = 0x08;
pub(crate) const PASTE_BOTTOM: u8 = 0x10;

/// Paste setting of a through-hole pad, `g` = its geometry block of at least 103 bytes. A block too short for the
/// switch has a manual paste switched off (measured on a block of 103 bytes). The model has one paste setting for both
/// sides: a pad with paste on one side only is counted as skipped.
fn through_hole_paste(g: &[u8], skipped: &mut Vec<String>) -> tr_model::Expansion {
    let raw = i32_at(g, 86);
    if g[101] != 2 {
        return pad_expansion(raw, g[101]);
    }
    let switch = g.get(PAD_PASTE_SWITCH).copied().unwrap_or(0);
    let (top, bottom) = (switch & PASTE_TOP != 0, switch & PASTE_BOTTOM != 0);
    if !top && !bottom {
        return tr_model::Expansion::None;
    }
    if top != bottom {
        skipped.push(
            "through-hole pad with manual paste on one side only (read as paste on both sides)"
                .into(),
        );
    }
    let counts = switch & 4 == 0 && (switch & 2 != 0 || switch & 1 == 0);
    pad_expansion(if counts { raw } else { 0 }, 2)
}

/// How the manual masks of a through-hole pad differ between its sides; `g` = its geometry block, `p` = the pad with the
/// masks of that block, `tented` = its tenting bits (top, bottom).
fn mask_sides(g: &[u8], p: &tr_model::Pad, tented: (bool, bool)) -> tr_model::MaskSides {
    let one = |top: bool, bottom: bool| match (top, bottom) {
        (true, false) => Some(Side::Top),
        (false, true) => Some(Side::Bottom),
        _ => None,
    };
    let switch = g.get(PAD_PASTE_SWITCH).copied().unwrap_or(0);
    let manual = g.get(102) == Some(&2);
    let own = (manual && !tented.1 && g.len() >= PAD_BOTTOM + 5 && g[PAD_BOTTOM] == 1)
        .then(|| pad_expansion(i32_at(g, PAD_BOTTOM + 1), 2))
        .filter(|below| *below != p.solder_mask);
    tr_model::MaskSides {
        no_paste: one(switch & PASTE_TOP == 0, switch & PASTE_BOTTOM == 0)
            .filter(|_| g.get(101) == Some(&2)),
        tented: one(tented.0, tented.1).filter(|_| manual),
        own_bottom: own.map(|below| (below, p.solder_mask)),
    }
}

/// Flag byte "the bottom side has its own solder value" of a through-hole pad's geometry block; the value follows it.
/// Shorter records have neither.
pub(crate) const PAD_BOTTOM: usize = 120;

/// Head flag of a polygon pour's track that runs along the pour's border (N-051, measured: border 0x000E, hatch
/// 0x000C).
pub(crate) const POUR_OUTLINE_FLAG: u16 = 0x0002;

fn flags(h: &Head) -> PrimFlags {
    // 0x0200 = keepout (seen on every keep-out-layer track / arc and on copper keep-out arcs in the corpus);
    // 0x0004 CLEAR = locked (R3, census of 4 corpus boards: 0x000C on ordinary primitives, 0x0008 on the imported
    // mechanical-layer artwork and a few copper tracks / vias of one board – RefEDA oracle check pending).
    PrimFlags {
        locked: h.flags & PRIM_UNLOCKED == 0,
        keepout: h.flags & 0x0200 != 0,
        polygon_fill: h.polygon != 0xffff,
        pour_outline: false,
    }
}

fn is_designator_text(g: &[u8], text: &str) -> bool {
    g.get(41).copied() == Some(1) && !text.is_empty() && !text.starts_with('.')
}

/// Read a PcbDoc from compound-file bytes.
pub fn read_pcbdoc_bytes(name: &str, bytes: &[u8]) -> crate::Result<(Board, PcbReadStats)> {
    read_pcbdoc_mapped(name, bytes).map(|(b, st, _)| (b, st))
}

/// Which stream an object was read from (record index within that stream) – used by the writer to patch records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rec {
    Components,
    Pads,
    Tracks,
    Arcs,
    Vias,
    Fills,
    Regions,
    Texts,
    Bodies,
}

/// Object ID → (stream, record index) for every object the reader created from a record.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    pub recs: HashMap<u64, (Rec, usize)>,
    /// Net by file index (position in `Nets6`) – the writer encodes a net as this index (since R3 writer v1).
    pub nets: Vec<tr_model::NetId>,
    /// File layer id → copper stack index (the writer inverts it for new primitives).
    pub copper: HashMap<u8, u8>,
    /// Rule of every `Rules6` record, in record order (the rule itself, not its extra view rules).
    pub rules: Vec<tr_model::RuleId>,
}

impl SourceMap {
    fn put(&mut self, id: impl Into<tr_model::ObjectId>, r: Rec, ix: usize) {
        self.recs.insert(id.into().0, (r, ix));
    }
}

/// Read a PcbDoc and return the source map next to the board (writer support, R3).
pub fn read_pcbdoc_mapped(
    name: &str,
    bytes: &[u8],
) -> crate::Result<(Board, PcbReadStats, SourceMap)> {
    let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .map_err(|e| crate::Error::Format(format!("not a compound file: {e}")))?;
    let board_p = stream(&mut comp, "/Board6/Data")
        .map(|d| text_records(&d))
        .and_then(|v| v.into_iter().next())
        .unwrap_or_default();
    let (stackup, copper) = stack_from_board(&board_p);
    let mut b = BoardBuilder::new(2, mil(62.0));
    b.name(name)
        .stackup(stackup)
        .outline(outline_from(&board_p));
    b.origin(Point::new(
        length(board_p.get("ORIGINX").unwrap_or("0")),
        length(board_p.get("ORIGINY").unwrap_or("0")),
    ));
    b.set_grids(crate::pcbgrid::grids_from(&board_p));
    b.set_guides(crate::pcbgrid::guides_from(&board_p));
    b.drill_symbols(drill_symbols(
        &board_p,
        stream(&mut comp, "/DrillManager/Data").as_deref(),
    ));
    let region_data = stream(&mut comp, "/BoardRegions/Data").unwrap_or_default();
    let region_recs = bin_records(&region_data);
    let mut st = PcbReadStats {
        board_regions: region_recs.len(),
        ..Default::default()
    };
    // all or none: a missing region would make the copper on it lie outside the board
    let regions = region_recs.iter().map(|(_, r)| board_region_ring(r));
    match regions.collect::<Option<Vec<Contour>>>() {
        // several regions are joined to one shape; the overlay of the rule check holds about a metre
        Some(regions) if regions.len() > 1 && wider_than(&regions, tr_model::units::mm(1000.0)) => {
            (st.skipped).push("board regions (over 1 m wide; the board outline is used)".into());
        }
        Some(regions) if records_whole(&region_data) => {
            b.board_regions(regions);
        }
        _ => (st.skipped).push("board regions (malformed; the board outline is used)".into()),
    }
    // the u16 at 14..16 of a region's head counts its holes; RefEDA itself stores none here but respects one (Q-224)
    if region_recs
        .iter()
        .any(|(_, r)| r.len() > 15 && u16_at(r, 14) != 0)
    {
        (st.skipped).push("hole in a board region (not read)".into());
    }
    let mut map = SourceMap {
        copper: copper.clone(),
        ..Default::default()
    };

    // nets (index = position in the stream)
    let mut nets: Vec<NetId> = Vec::new();
    for p in stream(&mut comp, "/Nets6/Data")
        .map(|d| text_records(&d))
        .unwrap_or_default()
    {
        let id = b.net(p.get("NAME").unwrap_or(""));
        // Q-093: the colour of the net's connection lines and its "Hide Connections" switch
        let color = p.get("COLOR").and_then(|v| v.trim().parse::<u32>().ok());
        let hidden = p
            .get("VISIBLE")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("FALSE"));
        // Q-102: Edit Net › Remove Loops off
        let keep_loops = p
            .get("LOOPREMOVAL")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("FALSE"));
        if color.is_some() || hidden || keep_loops {
            if let Some(n) = b.net_mut(id) {
                n.color = color;
                n.hide_connections = hidden;
                n.keep_loops = keep_loops;
            }
        }
        nets.push(id);
    }
    st.nets = nets.len();
    map.nets = nets.clone();
    let net = |i: u16| -> Option<NetId> {
        if i == 0xffff {
            None
        } else {
            nets.get(i as usize).copied()
        }
    };
    for p in stream(&mut comp, "/Classes6/Data")
        .map(|d| text_records(&d))
        .unwrap_or_default()
    {
        if p.get_i64("KIND") == Some(0) {
            let members: Vec<NetId> = (0..10_000)
                .map_while(|k| p.get(&format!("M{k}")))
                .filter_map(|n| b.board().net_by_name(n).map(|x| x.id))
                .collect();
            b.add_net_class(p.get("NAME").unwrap_or(""), members);
        } else if p.get_i64("KIND") == Some(1) {
            // component classes (Q-059; KIND=1 records list designators as M0, M1 … on the whole corpus)
            let members: Vec<String> = (0..100_000)
                .map_while(|k| p.get(&format!("M{k}")))
                .map(str::to_string)
                .collect();
            let auto = p.flag("SUPERCLASS") || p.flag("AUTOGENERATEDCLASS");
            b.add_component_class(p.get("NAME").unwrap_or(""), members, auto);
        } else if p.get_i64("KIND") == Some(6) {
            // differential pair classes (Q-054; KIND=6 records list pair names – 1 user record and the
            // superclass "All Differential Pairs" per board on the corpus)
            let members: Vec<String> = (0..100_000)
                .map_while(|k| p.get(&format!("M{k}")))
                .map(str::to_string)
                .collect();
            b.add_diff_pair_class(p.get("NAME").unwrap_or(""), members, p.flag("SUPERCLASS"));
        } else if p.get_i64("KIND") == Some(7) {
            // polygon classes (Q-101; KIND=7 = the superclass "All Polygons" on every corpus board, no user class –
            // members are taken as pour names like the other kinds' M0, M1 …, UNVERIFIED)
            let members: Vec<String> = (0..100_000)
                .map_while(|k| p.get(&format!("M{k}")))
                .map(str::to_string)
                .collect();
            b.add_polygon_class(p.get("NAME").unwrap_or(""), members, p.flag("SUPERCLASS"));
        }
    }
    // differential pairs (text records: NAME, POSITIVENETNAME, NEGATIVENETNAME) – both nets must exist
    for p in stream(&mut comp, "/DifferentialPairs6/Data")
        .map(|d| text_records(&d))
        .unwrap_or_default()
    {
        let by = |k: &str| {
            p.get(k)
                .and_then(|n| b.board().net_by_name(n).map(|x| x.id))
        };
        if let (Some(pos), Some(neg)) = (by("POSITIVENETNAME"), by("NEGATIVENETNAME")) {
            b.add_diff_pair(p.get("NAME").unwrap_or(""), pos, neg);
        }
    }

    // components
    let mut comps: Vec<ComponentId> = Vec::new();
    let mut comp_show: HashMap<ComponentId, (bool, bool)> = HashMap::new();
    for p in stream(&mut comp, "/Components6/Data")
        .map(|d| text_records(&d))
        .unwrap_or_default()
    {
        let side = if p
            .get("LAYER")
            .is_some_and(|l| l.eq_ignore_ascii_case("BOTTOM"))
        {
            Side::Bottom
        } else {
            Side::Top
        };
        let pos = Point::new(
            length(p.get("X").unwrap_or("0")),
            length(p.get("Y").unwrap_or("0")),
        );
        let id = b.add_component(
            p.get("SOURCEDESIGNATOR").unwrap_or(""),
            p.get("PATTERN").unwrap_or(""),
            pos,
            float(p.get("ROTATION")),
            side,
        );
        if let Some(cm) = b.component_mut(id) {
            cm.locked = p.flag("LOCKED");
            cm.height = length(p.get("HEIGHT").unwrap_or("0"));
            cm.library = p.get("SOURCEFOOTPRINTLIBRARY").unwrap_or("").to_string();
            // comment = the comment text (set below from the comment-flagged text); description as a parameter
            cm.comment = p.get("SOURCEDESCRIPTION").unwrap_or("").to_string();
            if let Some(d) = p.get("SOURCEDESCRIPTION") {
                cm.parameters.insert("Description".into(), d.to_string());
            }
            // schematic link (Q-044): kept whenever the record names a source at all
            if [
                "SOURCEUNIQUEID",
                "SOURCEDESIGNATOR",
                "SOURCEHIERARCHICALPATH",
            ]
            .iter()
            .any(|k| p.get(k).is_some())
            {
                let g = |k: &str| p.get(k).unwrap_or("").to_string();
                cm.source = Some(tr_model::SourceLink {
                    unique_id: g("SOURCEUNIQUEID"),
                    hierarchical_path: g("SOURCEHIERARCHICALPATH"),
                    footprint_library: g("SOURCEFOOTPRINTLIBRARY"),
                    component_library: g("SOURCECOMPONENTLIBRARY"),
                    lib_reference: g("SOURCELIBREFERENCE"),
                    description: g("SOURCEDESCRIPTION"),
                });
            }
            // library reference of the source part (LOUT 24): ODB++ / IPC-2581 part names
            if let Some(r) = p.get("SOURCELIBREFERENCE").filter(|r| !r.is_empty()) {
                cm.parameters.insert("LibReference".into(), r.to_string());
            }
            // component type (R20261102T2207): the newest of COMPONENTKINDVERSION3 / …VERSION2 / COMPONENTKIND – a
            // "Standard (No BOM)" part keeps COMPONENTKIND=0 and carries 5 in VERSION2 (corpus: mounting holes,
            // fiducials; a net tie has COMPONENTKIND=4). RefEDA's per-variant pick and place leaves those kinds out
            // (OutJob IncludeStandardNoBOM=False) – tr-ui tests/pnp_variants_reference.rs
            if let Some(k) = [
                "COMPONENTKINDVERSION3",
                "COMPONENTKINDVERSION2",
                "COMPONENTKIND",
            ]
            .iter()
            .find_map(|k| p.get_i64(k))
            {
                cm.kind = tr_model::ComponentKind::from_code(k);
            }
        }
        comp_show.insert(
            id,
            (
                p.get("NAMEON")
                    .is_none_or(|v| !v.eq_ignore_ascii_case("FALSE")),
                p.get("COMMENTON")
                    .is_none_or(|v| !v.eq_ignore_ascii_case("FALSE")),
            ),
        );
        map.put(id, Rec::Components, comps.len());
        comps.push(id);
    }
    st.components = comps.len();
    // component parameters (R20261104T0107): PrimitiveParameters = text records in groups – a head record
    // `PRIMITIVEID=<Components6 UNIQUEID>|ID=Component#<index>|[APPURTENANCE=Footprint|System]|VARIANTGUID=…|COUNT=n`
    // followed by n `NAME=…|VALUE=…|ISIMPORTED=…` records. The group without APPURTENANCE and with an empty VARIANTGUID
    // holds the component's own parameters (incl. Value) – RefEDA's ODB++ export writes exactly these as PRP lines.
    // `UNICODE__VALUE` / `UNICODE__NAME` = the value / name as decimal code points (comma list) when it is not plain
    // ASCII (865 of 865 corpus records with a character above 127).
    {
        let mut group: Option<(Option<usize>, usize)> = None; // (component index if the user group, records left)
        for p in stream(&mut comp, "/PrimitiveParameters/Data")
            .map(|d| text_records(&d))
            .unwrap_or_default()
        {
            if p.get("PRIMITIVEID").is_some() {
                let ix = p
                    .get("ID")
                    .and_then(|v| v.strip_prefix("Component#"))
                    .and_then(|v| v.parse::<usize>().ok());
                let user = p.get("APPURTENANCE").is_none()
                    && p.get("VARIANTGUID").is_none_or(|v| v.is_empty());
                let ix = ix.filter(|_| user);
                if let Some(cm) = ix
                    .and_then(|i| comps.get(i))
                    .and_then(|&id| b.component_mut(id))
                {
                    cm.user_parameters = Some(Vec::new());
                }
                group = Some((ix, p.get_i64("COUNT").unwrap_or(0).max(0) as usize));
                continue;
            }
            let Some((ix, left)) = group.as_mut() else {
                continue;
            };
            if *left == 0 {
                continue;
            }
            *left -= 1;
            let Some(id) = ix.and_then(|i| comps.get(i).copied()) else {
                continue;
            };
            // the `UNICODE__` form of a name / value wins over its Windows-1252 bytes
            let (name, value) = crate::pcbwrite_params::parameter_of(&p);
            if let Some(list) = b
                .component_mut(id)
                .and_then(|cm| cm.user_parameters.as_mut())
            {
                list.push((name, value));
            }
        }
    }
    let compo = |i: u16| -> Option<ComponentId> {
        if i == 0xffff {
            None
        } else {
            comps.get(i as usize).copied()
        }
    };

    // tracks; a track with a polygon index is linked to its pour once the polygons are read (Q-121)
    let mut pour_tracks: Vec<(tr_model::TrackId, u16)> = Vec::new();
    for (rec_ix, (t, r)) in bin_records(&stream(&mut comp, "/Tracks6/Data").unwrap_or_default())
        .into_iter()
        .enumerate()
    {
        let h = head(r);
        let Some(layer) = layer_of(h.layer, &copper) else {
            st.skipped
                .push(format!("track type {t} on layer id {}", h.layer));
            continue;
        };
        let layer = mech_beyond_16(r, 41, layer);
        let id = b.add_track(
            layer,
            Point::new(c(r, 13), c(r, 17)),
            Point::new(c(r, 21), c(r, 25)),
            c(r, 29),
            net(h.net),
        );
        if let Some(x) = b.track_mut(id) {
            x.component = compo(h.component);
            x.flags = flags(&h);
            // Q-121 (N-051, measured): head flag 0x0002 of a pour's track = it runs along the pour's border
            x.flags.pour_outline = h.polygon != 0xffff && h.flags & POUR_OUTLINE_FLAG != 0;
            x.union_index =
                crate::smartunion::union_index_at(r, crate::smartunion::TRACK_UNION_OFFSET);
        }
        if h.polygon != 0xffff {
            pour_tracks.push((id, h.polygon));
        }
        map.put(id, Rec::Tracks, rec_ix);
        st.tracks += 1;
    }
    // arcs
    for (rec_ix, (_, r)) in bin_records(&stream(&mut comp, "/Arcs6/Data").unwrap_or_default())
        .into_iter()
        .enumerate()
    {
        let h = head(r);
        let Some(layer) = layer_of(h.layer, &copper) else {
            continue;
        };
        let layer = mech_beyond_16(r, 52, layer);
        let id = b.add_arc(
            layer,
            Point::new(c(r, 13), c(r, 17)),
            c(r, 21),
            f64_at(r, 25),
            f64_at(r, 33),
            c(r, 41),
            net(h.net),
        );
        if let Some(x) = b.arc_mut(id) {
            x.component = compo(h.component);
            x.flags = flags(&h);
            x.union_index =
                crate::smartunion::union_index_at(r, crate::smartunion::ARC_UNION_OFFSET);
        }
        map.put(id, Rec::Arcs, rec_ix);
        st.arcs += 1;
    }
    // vias: from / to copper layer ids at 29 / 30
    let mut via_ids = Vec::new();
    for (rec_ix, (_, r)) in bin_records(&stream(&mut comp, "/Vias6/Data").unwrap_or_default())
        .into_iter()
        .enumerate()
    {
        let h = head(r);
        let from = copper
            .get(&r.get(29).copied().unwrap_or(1))
            .copied()
            .unwrap_or(0);
        let to = copper
            .get(&r.get(30).copied().unwrap_or(32))
            .copied()
            .unwrap_or(b.board().copper_count().saturating_sub(1));
        let id = b.add_via_span(
            Point::new(c(r, 13), c(r, 17)),
            c(r, 21),
            c(r, 25),
            from,
            to,
            net(h.net),
        );
        // solder-mask expansion mode byte @66 (RefEDA oracle R20261105T0108: 2 → SolderMaskExpansionMode manual,
        // other bytes 63 / 64 / 67 no effect, 0 / 1 read back as "from rule"), value i32 @54. Only a MANUAL via is tented
        // by the head flag bits 0x0020 (top) / 0x0040 (bottom) – same as pads; a "from rule" via follows the
        // SolderMaskExpansion rule (R20261104T2109: clearing the bits changes nothing there), set after the rules.
        let manual = r.get(66) == Some(&2);
        if let Some(x) = b.via_mut(id) {
            x.flags = flags(&h);
            // a via of a footprint names its component like every other primitive (u16 at 7 – Q-096 phase 5)
            x.component = compo(h.component);
            if manual {
                let v = i32_at(r, 54);
                x.solder_mask = if v <= PAD_NO_OPENING {
                    tr_model::Expansion::None
                } else {
                    tr_model::Expansion::Manual(from_refeda(v as i64))
                };
                x.tented_top = h.flags & VIA_TENTED_TOP != 0;
                x.tented_bottom = h.flags & VIA_TENTED_BOTTOM != 0;
            }
        }
        if !manual {
            via_ids.push(id);
        }
        map.put(id, Rec::Vias, rec_ix);
        st.vias += 1;
    }
    // fills
    for (rec_ix, (_, r)) in bin_records(&stream(&mut comp, "/Fills6/Data").unwrap_or_default())
        .into_iter()
        .enumerate()
    {
        let h = head(r);
        let Some(layer) = layer_of(h.layer, &copper) else {
            continue;
        };
        let layer = mech_beyond_16(r, 42, layer);
        let id = b.add_fill(
            layer,
            Point::new(c(r, 13), c(r, 17)),
            Point::new(c(r, 21), c(r, 25)),
            f64_at(r, 29),
            net(h.net),
        );
        if let Some(x) = b.fill_mut(id) {
            x.component = compo(h.component);
            x.flags = flags(&h);
        }
        map.put(id, Rec::Fills, rec_ix);
        st.fills += 1;
    }
    // pads: 6 length-prefixed blocks (name, ?, ?, ?, geometry, per-layer)
    let pdata = stream(&mut comp, "/Pads6/Data").unwrap_or_default();
    let mut pad_by_rec: std::collections::HashMap<usize, tr_model::PadId> = Default::default();
    let mut rule_tent_pads: Vec<(tr_model::PadId, u8)> = Vec::new();
    let mut i = 0usize;
    let mut rec_ix = 0usize;
    while i < pdata.len() {
        let this_ix = rec_ix;
        rec_ix += 1;
        i += 1; // record type
        let mut blocks: Vec<&[u8]> = Vec::with_capacity(6);
        for _ in 0..6 {
            if i + 4 > pdata.len() {
                break;
            }
            let n =
                u32::from_le_bytes([pdata[i], pdata[i + 1], pdata[i + 2], pdata[i + 3]]) as usize;
            let end = (i + 4 + n).min(pdata.len());
            blocks.push(&pdata[i + 4..end]);
            i = end;
        }
        if blocks.len() < 5 || blocks[4].len() < 62 {
            st.skipped.push("pad with a short geometry block".into());
            continue;
        }
        let name = blocks[0]
            .get(1..)
            .map(|s| s.iter().map(|&b| b as char).collect::<String>())
            .unwrap_or_default();
        let g = blocks[4];
        let h = head(g);
        let per = blocks.get(5).copied().unwrap_or(&[]);
        let pos = Point::new(c(g, 13), c(g, 17));
        let shape_of = |code: u8, sx: Coord, sy: Coord, layer_idx: usize| -> PadShape {
            // alternative shape per layer: 32-entry tables at 532 (shape code, 9 = rounded rectangle) and 564 (corner
            // radius %) of the per-layer block – same offsets in the 651-, 666- and 681-byte blocks of the corpus
            // (every one of the 2 951 blocks has uniform tables there; LOUT request 20 – 555 / 587 was wrong for
            // the bottom layer)
            let alt = per.get(532 + layer_idx).copied().unwrap_or(0);
            let radius = per.get(564 + layer_idx).copied().unwrap_or(0);
            let kind = if per.len() >= 596 && alt == 9 {
                PadShapeKind::RoundedRect {
                    radius_pct: radius.min(100),
                }
            } else {
                match code {
                    2 => PadShapeKind::Rect,
                    3 => PadShapeKind::Octagon,
                    _ => PadShapeKind::Round,
                }
            };
            PadShape::Simple {
                kind,
                size_x: sx,
                size_y: sy,
                offset: Point::ORIGIN,
            }
        };
        let top = shape_of(g[49], c(g, 21), c(g, 25), 0);
        let mid = shape_of(g[50], c(g, 29), c(g, 33), 1);
        let bot = shape_of(g[51], c(g, 37), c(g, 41), 31);
        let hole_d = c(g, 45);
        let rot = f64_at(g, 52);
        let plated = g.get(60).copied().unwrap_or(1) != 0;
        // hole kind (R20261102T2207, RefEDA oracle: all 8 slot holes of two corpus boards): per-layer block byte 262 =
        // hole type (0 round, 2 slot; 1 = square by RefEDA's numbering – no corpus instance), i32 at 263 = slot length
        // end to end (RefEDA HoleWidth; the hole diameter is the slot width), f64 at 267 = hole rotation relative to
        // the pad (0 on every corpus slot – other angles UNVERIFIED)
        let mut hole = Hole::round(hole_d, plated);
        if per.len() >= 275 {
            match per[262] {
                2 => {
                    let length = c(per, 263);
                    let r = f64_at(per, 267);
                    if length > 0 {
                        hole.kind = HoleKind::Slot {
                            length,
                            rotation: if r.is_finite() { r } else { 0.0 },
                        };
                    }
                }
                1 => hole.kind = HoleKind::Square,
                _ => {}
            }
        }
        let id = if h.layer == 74 {
            b.add_th_pad(
                compo(h.component),
                &name,
                pos,
                top.clone(),
                hole,
                net(h.net),
            )
        } else {
            let layer = layer_of(h.layer, &copper).unwrap_or(Layer::Copper(0));
            let sh = if h.layer == 32 {
                bot.clone()
            } else {
                top.clone()
            };
            b.add_smd_pad(compo(h.component), &name, pos, layer, sh, net(h.net))
        };
        if let Some(p) = b.pad_mut(id) {
            p.rotation = rot;
            p.flags = flags(&h);
            // paste / solder-mask "no opening" (census R20261104T1108 on the RefEDA ODB++ oracle board, 553 pads):
            // geometry i32 @86 = paste-mask expansion, @90 = solder-mask expansion (internal units); a value
            // <= PAD_NO_OPENING means RefEDA writes no paste (41 pads) / no mask opening (18 pads) for that pad,
            // whatever the rule; other values keep the rule-driven expansion (unchanged)
            if g.len() >= 103 {
                p.paste_mask = if h.layer == 74 {
                    through_hole_paste(g, &mut st.skipped)
                } else {
                    pad_expansion(i32_at(g, 86), g[101])
                };
                p.solder_mask = pad_expansion(i32_at(g, 90), g[102]);
            } else if g.len() >= 94 {
                if i32_at(g, 86) <= PAD_NO_OPENING {
                    p.paste_mask = tr_model::Expansion::None;
                }
                if i32_at(g, 90) <= PAD_NO_OPENING {
                    p.solder_mask = tr_model::Expansion::None;
                }
            }
            // tented pads (RefEDA oracle R20261104T2308, IsTenting_Top / _Bottom per pad on patched copies): the head
            // flag bits 0x20 (top) / 0x40 (bottom) tent a pad ONLY when its solder-mask expansion mode is manual
            // (geometry byte 102 = 2) – clearing the bits untents the corpus' two manual top pads, setting them on
            // "from rule" pads changes nothing, setting them together with mode 2 tents exactly the flagged sides
            // (top / bottom SMD and through-hole pads). A "from rule" pad follows the SolderMaskExpansion rule's
            // ISTENTINGTOP / ISTENTINGBOTTOM (applied after the rules are read, like vias). The model's pad mask has no
            // side, so a through-hole pad tented on ONE side keeps its openings (counted).
            let (tt, tb) = (
                h.flags & VIA_TENTED_TOP != 0,
                h.flags & VIA_TENTED_BOTTOM != 0,
            );
            if h.layer == 74 {
                p.read_sides = mask_sides(g, p, (tt, tb));
            }
            if g.get(102) == Some(&2) {
                apply_pad_tenting(p, h.layer, tt, tb, &mut st.skipped);
            } else if p.solder_mask == tr_model::Expansion::FromRules {
                rule_tent_pads.push((id, h.layer));
            }
            if let PadStack::Through { mid: m, bottom, .. } = &mut p.stack {
                *m = mid;
                *bottom = bot;
            }
        }
        map.put(id, Rec::Pads, this_ix);
        pad_by_rec.insert(this_ix, id);
        st.pads += 1;
    }
    // texts: type 5 | u32 len | geometry | u32 len | pascal string (special strings like ".Designator" kept raw)
    let tdata = stream(&mut comp, "/Texts6/Data").unwrap_or_default();
    // Unicode texts (LOUT 26a): the 8-bit pascal string is a stand-in where the text has non-Latin-1 characters
    let wide = stream(&mut comp, "/WideStrings6/Data")
        .map(|d| wide_strings(&d))
        .unwrap_or_default();
    let mut i = 0usize;
    let mut rec_ix = 0usize;
    while i + 5 <= tdata.len() {
        let this_ix = rec_ix;
        rec_ix += 1;
        let n =
            u32::from_le_bytes([tdata[i + 1], tdata[i + 2], tdata[i + 3], tdata[i + 4]]) as usize;
        let g = &tdata[i + 5..(i + 5 + n).min(tdata.len())];
        i = (i + 5 + n).min(tdata.len());
        let mut text = String::new();
        if i + 4 <= tdata.len() {
            let n2 =
                u32::from_le_bytes([tdata[i], tdata[i + 1], tdata[i + 2], tdata[i + 3]]) as usize;
            let blk = &tdata[i + 4..(i + 4 + n2).min(tdata.len())];
            if let Some((&l, rest)) = blk.split_first() {
                text = rest.iter().take(l as usize).map(|&b| b as char).collect();
            }
            i = (i + 4 + n2).min(tdata.len());
        }
        if g.len() >= 119 {
            let wi = u32::from_le_bytes([g[115], g[116], g[117], g[118]]);
            if let Some(w) = wide.get(&wi) {
                if !w.is_empty() {
                    text = w.clone();
                }
            }
        }
        let h = head(g);
        let Some(layer) = layer_of(h.layer, &copper) else {
            continue;
        };
        let layer = mech_beyond_16(g, 226, layer);
        let id = b.add_text(layer, Point::new(c(g, 13), c(g, 17)), c(g, 21), &text);
        let owner = compo(h.component);
        if let Some(t) = b.text_mut(id) {
            t.rotation = f64_at(g, 27);
            t.mirrored = g.get(35).copied().unwrap_or(0) != 0;
            t.stroke_width = c(g, 36);
            let (font, inverted) = text_style(g);
            t.font = font;
            t.inverted = inverted;
            t.component = owner;
            // byte 41 = 1 marks the component's designator text (exactly one per component on the corpus); its
            // string is the BOARD designator (multi-channel parts: e.g. "R5_A_1" while SOURCEDESIGNATOR = "R5")
            let is_designator = g.get(41).copied() == Some(1);
            // byte 40 = 1 marks the component's comment text (exactly one per component on every corpus board)
            let is_comment = g.get(40).copied() == Some(1);
            t.role = match text.to_ascii_lowercase().as_str() {
                ".designator" => TextRole::Designator,
                ".comment" => TextRole::Comment,
                _ if is_designator && owner.is_some() => TextRole::Designator,
                _ if is_comment && owner.is_some() => TextRole::Comment,
                _ => TextRole::Free,
            };
            // the component's NAMEON / COMMENTON switch its designator / comment text (byte-flagged ones)
            if let Some(o) = owner {
                let (name_on, comment_on) = comp_show.get(&o).copied().unwrap_or((true, true));
                t.hidden = (is_designator && !name_on) || (is_comment && !comment_on);
            }
            t.flags = flags(&h);
        }
        if g.get(40).copied() == Some(1) && !text.is_empty() && !text.starts_with('.') {
            if let Some(cm) = owner.and_then(|o| b.component_mut(o)) {
                cm.comment = text.clone();
            }
        }
        if is_designator_text(g, &text) {
            if let Some(cm) = owner.and_then(|o| b.component_mut(o)) {
                if cm.designator != text {
                    let src = std::mem::replace(&mut cm.designator, text.clone());
                    cm.parameters.insert("SourceDesignator".into(), src);
                }
            }
        }
        map.put(id, Rec::Texts, this_ix);
        st.texts += 1;
    }
    // polygons (outline + settings); their fill comes as regions with the polygon index
    let mut polys = Vec::new();
    for p in stream(&mut comp, "/Polygons6/Data")
        .map(|d| text_records(&d))
        .unwrap_or_default()
    {
        let layer = p
            .get("LAYER")
            .and_then(|l| layer_by_name(l, &copper))
            .unwrap_or(Layer::Copper(0));
        let pn = p
            .get_i64("NET")
            .and_then(|n| u16::try_from(n).ok())
            .and_then(net);
        let settings = pour_settings(&p);
        // names are sometimes stored as comma-separated character codes ("71,78,68" = "GND")
        let raw_name = p.get("NAME").unwrap_or("");
        let name: String = if !raw_name.is_empty()
            && raw_name.split(',').all(|c| c.trim().parse::<u8>().is_ok())
        {
            raw_name
                .split(',')
                .map(|c| c.trim().parse::<u8>().unwrap_or(b'?') as char)
                .collect()
        } else {
            raw_name.to_string()
        };
        let id = b.add_polygon(&name, layer, outline_from(&p), pn, settings);
        if let Some(x) = b.polygon_mut(id) {
            // LOCKED = the Properties tick "Locked" (the same key locks a component); PRIMITIVELOCK is another
            // switch (the fill primitives) and is not read
            x.flags.locked = p.flag("LOCKED");
            x.shelved = p.flag("SHELVED");
            x.auto_name = p.flag("AUTONAME");
            x.ignore_violations = p.flag("IGNOREVIOLATIONS");
        }
        polys.push(id);
    }
    st.polygons = polys.len();
    // Q-121: the polygon index of a track = the record index of its pour in Polygons6 (N-051, measured); the link
    // is kept for hatched / outline-only pours only – the writer rewrites those tracks when the pour is saved anew
    for (t, ix) in pour_tracks {
        let pour = polys.get(usize::from(ix)).copied().filter(|p| {
            b.board()
                .polygon(*p)
                .is_some_and(|p| !matches!(p.settings.fill, PourFill::Solid))
        });
        if let Some(x) = b.track_mut(t) {
            x.pour = pour;
        }
    }
    // regions: head + 5 bytes + u32 props length + props + u32 n + n × (f64 x, f64 y) [+ holes]
    let mut poly_fill: HashMap<u16, Vec<Shape>> = HashMap::new();
    // Q-109: a record with ISSHAPEBASED=TRUE keeps its true arcs only in the ShapeBasedRegions6 copy (same order;
    // Regions6 holds the outline flattened) – its outer ring is taken from there
    let sb_data = stream(&mut comp, "/ShapeBasedRegions6/Data").unwrap_or_default();
    let sb_recs = bin_records(&sb_data);
    for (rec_ix, (_, r)) in bin_records(&stream(&mut comp, "/Regions6/Data").unwrap_or_default())
        .into_iter()
        .enumerate()
    {
        let h = head(r);
        let pl = i32_at(r, 18).max(0) as usize;
        let props = parse_props(r.get(22..22 + pl).unwrap_or(&[]));
        let mut o = 22 + pl;
        // Q-183: a ring is `u32 n` + n points of two f64; a count larger than the bytes left in the record or a
        // coordinate that is not a finite 32-bit length makes the ring malformed (`Err`) – nothing is allocated
        // beyond what the record can hold
        let read_ring = |o: &mut usize| -> Result<Contour, ()> {
            let n = usize::try_from(i32_at(r, *o)).map_err(|_| ())?;
            *o += 4;
            if n > r.len().saturating_sub(*o) / 16 {
                return Err(());
            }
            let mut pts = Vec::with_capacity(n);
            for _ in 0..n {
                let x = refeda_f64(f64_at(r, *o)).ok_or(())?;
                let y = refeda_f64(f64_at(r, *o + 8)).ok_or(())?;
                *o += 16;
                pts.push(Point::new(x, y));
            }
            Ok(Contour::from_points(pts))
        };
        let Ok(mut outer) = read_ring(&mut o) else {
            // Q-227 phase 5c: a record left out is said, never dropped silently
            st.skipped.push("region with a malformed outline".into());
            continue;
        };
        if h.polygon == 0xffff && props.get("ISSHAPEBASED") == Some("TRUE") {
            if let Some(c) = sb_recs
                .get(rec_ix)
                .and_then(|(_, sr)| shape_based_outer(sr))
            {
                outer = c;
            }
        }
        // holes: more rings (u32 n + n points) until the record ends (checked on all 7192 region records of the
        // corpus: outer + rings consume each record exactly); the head's u16 at 14..16 holds their count (Q-143,
        // RefEDA 26 measured, refeda-session Item 6h) – the rings themselves are what the reader trusts
        // a malformed hole ring ends the list (the rings read so far are kept)
        let mut holes: Vec<Contour> = Vec::new();
        while o + 4 <= r.len() {
            match read_ring(&mut o) {
                Ok(ring) => holes.push(ring),
                Err(()) => break,
            }
        }
        let shape = Shape { outer, holes };
        let Some(layer) = layer_of(h.layer, &copper) else {
            st.skipped.push(format!("region on layer id {}", h.layer));
            continue;
        };
        if h.polygon != 0xffff {
            poly_fill.entry(h.polygon).or_default().push(shape);
            continue;
        }
        // Q-143: KIND 4 = Cavity with its depth in CAVITYHEIGHT (RefEDA 26 measured, refeda-session Item 6h:
        // eRegionKind_Cavity 4, `CAVITYHEIGHT=20mil` / `12.5mil`, the key written on every region, `0mil` default)
        // Q-224 (RefEDA 26 measured): RefEDA stores a board cut-out as `KIND=0` with `ISBOARDCUTOUT=TRUE`, layer byte
        // Keep-Out and `V7_LAYER=MULTILAYER`; it takes `KIND=3` alone as one too. Its layer here is Multi-Layer.
        let kind = match props.get_i64("KIND").unwrap_or(0) {
            _ if props.flag("ISBOARDCUTOUT") => RegionKind::BoardCutout,
            1 => RegionKind::PolygonCutout,
            3 => RegionKind::BoardCutout,
            4 => RegionKind::Cavity,
            _ => RegionKind::Copper,
        };
        let layer = match kind {
            RegionKind::BoardCutout if layer == Layer::KeepOut => Layer::MultiLayer,
            _ => layer,
        };
        let id = b.add_region(layer, shape, kind, net(h.net));
        if let Some(x) = b.region_mut(id) {
            if kind == RegionKind::Cavity {
                x.cavity_height = props.get("CAVITYHEIGHT").map(length).unwrap_or(0);
            }
            x.component = compo(h.component);
            x.flags = flags(&h);
            // custom pad shape (R20261104T1510): PADINDEX = the pad record (1-based; corpus: 0-based hits a neighbour pad
            // and leaves the anchor flash) this region is the shape of
            x.pad = props
                .get_i64("PADINDEX")
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| pad_by_rec.get(&i.checked_sub(1)?).copied());
        }
        map.put(id, Rec::Regions, rec_ix);
        st.regions += 1;
    }
    // component 3D bodies: binary head (layer, flags, …, component index at 7) + u32 length + |K=V| props +
    // u32 vertex count + (f64 x, f64 y) vertices in RefEDA units (observed on the corpus)
    for (rec_ix, (_, r)) in
        bin_records(&stream(&mut comp, "/ComponentBodies6/Data").unwrap_or_default())
            .into_iter()
            .enumerate()
    {
        let h = head(r);
        if r.len() < 22 {
            continue;
        }
        let pl = u32::from_le_bytes([r[18], r[19], r[20], r[21]]) as usize;
        let pend = (22 + pl).min(r.len());
        let p = parse_props(&r[22..pend]);
        let layer = p
            .get("V7_LAYER")
            .and_then(|n| layer_by_name(n, &copper))
            .or_else(|| layer_of(h.layer, &copper))
            .unwrap_or(Layer::Mechanical(1));
        let owner = compo(h.component);
        let side = owner
            .and_then(|c| b.board().component(c).map(|c| c.side))
            .unwrap_or(Side::Top);
        let model = if p.get("MODEL.MODELTYPE") == Some("1") {
            BodyModel::Step {
                model_id: p.get("MODELID").unwrap_or("").to_string(),
            }
        } else {
            BodyModel::Extruded
        };
        let id = b.add_body(
            owner,
            layer,
            side,
            model,
            Point::new(
                length(p.get("MODEL.2D.X").unwrap_or("0")),
                length(p.get("MODEL.2D.Y").unwrap_or("0")),
            ),
            [
                float(p.get("MODEL.3D.ROTX")),
                float(p.get("MODEL.3D.ROTY")),
                float(p.get("MODEL.3D.ROTZ")),
            ],
            length(p.get("MODEL.3D.DZ").unwrap_or("0")),
        );
        let mut pts = Vec::new();
        if pend + 4 <= r.len() {
            let n = u32::from_le_bytes([r[pend], r[pend + 1], r[pend + 2], r[pend + 3]]) as usize;
            for k in 0..n {
                let o = pend + 4 + k * 16;
                if o + 16 > r.len() {
                    break;
                }
                let (Some(x), Some(y)) = (refeda_f64(f64_at(r, o)), refeda_f64(f64_at(r, o + 8)))
                else {
                    pts.clear();
                    break;
                };
                pts.push(Point::new(x, y));
            }
        }
        if let Some(x) = b.body_mut(id) {
            x.outline = Contour::from_points(pts);
            x.standoff = length(p.get("STANDOFFHEIGHT").unwrap_or("0"));
            x.overall = length(p.get("OVERALLHEIGHT").unwrap_or("0"));
        }
        map.put(id, Rec::Bodies, rec_ix);
        st.bodies += 1;
    }
    // embedded models: u32-length-prefixed |K=V| records; record i <-> stream /Models/<i> (zlib STEP), if present
    for (i, p) in stream(&mut comp, "/Models/Data")
        .map(|d| text_records(&d))
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        let has = comp.exists(format!("/Models/{i}"));
        b.add_embedded_model(EmbeddedModel {
            id: p.get("ID").unwrap_or("").to_string(),
            name: p.get("NAME").unwrap_or("").to_string(),
            checksum: p.get("CHECKSUM").unwrap_or("").to_string(),
            rotation: [
                float(p.get("ROTX")),
                float(p.get("ROTY")),
                float(p.get("ROTZ")),
            ],
            dz: length(p.get("DZ").unwrap_or("0")),
            stream: has.then_some(i as u32),
        });
        st.models += 1;
    }
    // design rules: u16 kind ordinal + u32 length + |K=V| text per rule. The record itself is kept on the rule
    // (`Rule::raw`); the typed view comes from tr-model `rule_record` (Q-041 phase 2).
    // Routing-layer keys of RoutingLayers records by the file's signal-layer ids: 1 = "TOP LAYER", 2…31 =
    // "MID LAYER 1…30", 32 = "BOTTOM LAYER" (key spelling from the corpus; the id ↔ name pairing is the layer-id
    // scheme of the stack reader).
    b.set_rule_layer_keys(
        copper
            .iter()
            .filter_map(|(id, ix)| {
                let name = match *id {
                    1 => "TOP LAYER".to_string(),
                    2..=31 => format!("MID LAYER {}", id - 1),
                    32 => "BOTTOM LAYER".to_string(),
                    _ => return None,
                };
                Some((format!("{name}_V5"), *ix))
            })
            .collect(),
    );
    let mut rule_tent = HashMap::new();
    if let Some(d) = stream(&mut comp, "/Rules6/Data") {
        let mut i = 0usize;
        while i + 6 <= d.len() {
            let ordinal = u16::from_le_bytes([d[i], d[i + 1]]);
            let n = u32::from_le_bytes([d[i + 2], d[i + 3], d[i + 4], d[i + 5]]) as usize;
            let end = (i + 6 + n).min(d.len());
            let p = parse_props(&d[i + 6..end]);
            i = end;
            let before = b.board().rules().len();
            let ignored = tr_model::rule_record::ignored_connect_options(&p.0);
            st.skipped.extend(ignored.into_iter().map(String::from));
            let id = b.add_rule_record(Some(ordinal), p.0);
            map.rules.push(id);
            // via / pad tenting of a SolderMaskExpansion rule (applied below)
            if let Some(t) = b.board().rules().get(id).and_then(|r| r.tenting) {
                rule_tent.insert(id, t);
            }
            st.rules += b.board().rules().len() - before;
        }
    }
    // Design Rule Checker options (Q-041 phase 5): one text record – u32 length, `|K=V…`, NUL – kept as it is
    if let Some(d) = stream(&mut comp, "/Design Rule Checker Options6/Data") {
        if d.len() >= 4 {
            let n = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
            let end = (4 + n).min(d.len());
            let p = parse_props(&d[4..end]);
            b.set_drc_options(tr_model::DrcOptions::from_record(p.0));
        }
    }
    if !b.board().drc_options().in_file() {
        // no record (or an empty one): the default options, so the Design Rule Checker window works on the board;
        // nothing is written until they are changed (Q-114)
        let rec = crate::sample::drc_options_record();
        b.set_drc_options(tr_model::DrcOptions::from_record(
            parse_props(rec.as_bytes()).0,
        ));
        st.drc_options_default = true;
    }
    // via tenting per side from the SolderMaskExpansion rule that applies to the via (no matching rule → not tented)
    for id in via_ids {
        let t = b.board().via(id).map(|v| {
            let side = |sd: Side| {
                b.board()
                    .via_mask_rule_on(v, sd)
                    .and_then(|r| rule_tent.get(&r.id).copied())
            };
            (
                side(Side::Top).is_some_and(|t| t.0),
                side(Side::Bottom).is_some_and(|t| t.1),
            )
        });
        if let (Some((top, bottom)), Some(x)) = (t, b.via_mut(id)) {
            x.tented_top = top;
            x.tented_bottom = bottom;
        }
    }
    // "from rule" pads: tenting per side from the SolderMaskExpansion rule that applies to the pad (R20261104T2308)
    for (id, layer) in rule_tent_pads {
        let t = b.board().pad(id).map(|p| {
            let side = |sd: Side| {
                b.board()
                    .pad_mask_rule_on(p, sd)
                    .and_then(|r| rule_tent.get(&r.id).copied())
            };
            (
                side(Side::Top).is_some_and(|t| t.0),
                side(Side::Bottom).is_some_and(|t| t.1),
            )
        });
        let mut tented = false;
        if let (Some((top, bottom)), Some(p)) = (t, b.pad_mut(id)) {
            apply_pad_tenting(p, layer, top, bottom, &mut st.skipped);
            tented = p.solder_mask == tr_model::Expansion::None;
        }
        if tented {
            // the opening is closed by the rule, not by the pad: a later change of the rules can give it back
            b.mark_rule_tented_pad(id);
        }
    }
    for (pi, shapes) in poly_fill {
        if let Some(pid) = polys.get(pi as usize) {
            if let Some(p) = b.polygon_mut(*pid) {
                // a shelved pour has no copper (RefEDA keeps its poured region in the file, N-051 measured; the
                // writer leaves those records as they are)
                if !p.shelved {
                    p.fill = Some(shapes);
                }
            }
        }
    }
    // SmartUnions (members carry the union index read above; docs/smartunion.md)
    if let Some(d) = stream(&mut comp, "/SmartUnions/Data") {
        let names = stream(&mut comp, "/UnionNames/Data")
            .map(|n| crate::smartunion::union_names(&n))
            .unwrap_or_default();
        b.set_smart_unions(crate::smartunion::parse_unions(&d, &names));
    }
    // dimension objects: RefEDA rebuilds their lines from the parameters (no Tracks6 records) – generated here
    if let Some(d) = stream(&mut comp, "/Dimensions6/Data") {
        let mut i = 0usize;
        let mut rec = 0u32;
        while i + 6 <= d.len() {
            let n = u32::from_le_bytes([d[i + 2], d[i + 3], d[i + 4], d[i + 5]]) as usize;
            let end = (i + 6 + n).min(d.len());
            let p = parse_props(&d[i + 6..end]);
            i = end;
            rec += 1;
            if let Some(dim) = dimension_lines(&p, &copper, b.board()) {
                // the record index lets the writer drop the record of a deleted dimension (UX baseline gap 8e)
                let assoc = (0..2).any(|k| {
                    p.get(&format!("REFERENCE{k}OBJECTSTRING"))
                        .map(str::trim)
                        .is_some_and(|v| !v.is_empty() && v != "NoObject")
                });
                b.push_dimension_from_file(dim, rec - 1, assoc);
                // its record: copy / paste clones it with shifted coordinates (gap 8e slice 3)
                let k = b.board().dimensions().len() - 1;
                b.set_dimension_file_record(k, p.0.clone());
            } else {
                st.skipped
                    .push("Dimensions6: dimension kind not generated (only linear)".into());
            }
        }
    }
    Ok((b.build(), st, map))
}

/// The lines RefEDA draws for a LINEAR dimension (`DIMENSIONKIND=1`), rules derived from the RefEDA lane's board dump
/// of a corpus board (22 dimensions → 176 lines, every one equal; R20261106T2009):
/// - the dimension line runs through (X1, Y1) at ANGLE; its ends are the two reference points projected onto it;
/// - extension lines (EXTENSIONLINEWIDTH) run along the normal from each reference point – starting EXTENSIONPICKGAP
///   past the referenced object (pad: its half size along the normal; track: half its width; no object: at the point)
///   – to EXTENSIONOFFSET beyond the dimension line (when the line lies inside that start gap, the extension runs
///   back across it);
/// - text position Auto: the line is cut around the text, from TEXT1 − TEXTGAP to the mirror point about the line's
///   middle shifted by −TEXTGAP (RefEDA's text box sits TEXTGAP off centre); arrows (ARROWSIZE long, ARROWSIZE/3 half
///   width, ARROWLINEWIDTH) point outward at both ends; when the text does not fit between the ends, the arrows sit
///   outside pointing inward and the line continues ARROWLENGTH past each end instead (no middle piece);
/// - text position Manual: the line is split in two halves at its middle, arrows inside.
///   Other kinds (angular, radial, leader …) are not generated yet (`None`).
pub(crate) fn dimension_lines(
    p: &Props,
    copper: &HashMap<u8, u8>,
    board: &Board,
) -> Option<tr_model::Dimension> {
    if p.get("DIMENSIONKIND").map(str::trim) != Some("1") {
        return None;
    }
    let layer = layer_by_name(p.get("LAYER")?, copper)?;
    let num = |k: &str| p.get(k).map(length);
    let ang = float(p.get("ANGLE")).to_radians();
    // unit vectors in f64: u along the dimension, n normal, w = u pointing to +x / +y
    let (ux, uy) = (ang.cos(), ang.sin());
    let (nx, ny) = (-uy, ux);
    let (wx, wy) = if ux + uy > 0.0 { (ux, uy) } else { (-ux, -uy) };
    let pt = |x: f64, y: f64| Point::new(x.round() as Coord, y.round() as Coord);
    let refs: Vec<(f64, f64)> = (0..2)
        .map(|k| {
            Some((
                num(&format!("REFERENCE{k}POINTX"))? as f64,
                num(&format!("REFERENCE{k}POINTY"))? as f64,
            ))
        })
        .collect::<Option<_>>()?;
    let x1 = (num("X1")? as f64, num("Y1")? as f64);
    let off = x1.0 * nx + x1.1 * ny;
    let pick = num("EXTENSIONPICKGAP").unwrap_or(0) as f64;
    let ext_off = num("EXTENSIONOFFSET").unwrap_or(0) as f64;
    let arrow = num("ARROWSIZE").unwrap_or(0) as f64;
    let arrow_len = num("ARROWLENGTH").unwrap_or(0) as f64;
    let gap = num("TEXTGAP").unwrap_or(0) as f64;
    let lw = num("LINEWIDTH").unwrap_or(0);
    let aw = num("ARROWLINEWIDTH").unwrap_or(lw);
    let ew = num("EXTENSIONLINEWIDTH").unwrap_or(lw);
    let mut lines = Vec::new();
    let mut line = |a: (f64, f64), z: (f64, f64), width: Coord| {
        lines.push(tr_model::DimLine {
            start: pt(a.0, a.1),
            end: pt(z.0, z.1),
            width,
        })
    };
    let mut ends = Vec::new();
    for (k, r) in refs.iter().enumerate() {
        let dist = off - (r.0 * nx + r.1 * ny);
        let e = (r.0 + dist * nx, r.1 + dist * ny);
        ends.push(e);
        let s = if dist >= 0.0 { 1.0 } else { -1.0 };
        let rp = Point::new(r.0.round() as Coord, r.1.round() as Coord);
        let near = |a: Point, b: Point| (a.x - b.x).abs() <= 25_400 && (a.y - b.y).abs() <= 25_400;
        let start_gap = match p.get(&format!("REFERENCE{k}OBJECTSTRING")).map(str::trim) {
            Some("Pad") => board
                .pads()
                .iter()
                .find(|q| near(q.position, rp))
                .map(|q| {
                    let top = match &q.stack {
                        tr_model::PadStack::Smd { shape, .. } => shape,
                        tr_model::PadStack::Through { top, .. } => top,
                    };
                    let (sx, sy) = match top {
                        tr_model::PadShape::Simple { size_x, size_y, .. } => (*size_x, *size_y),
                        _ => {
                            let r = q.bbox();
                            (r.max.x - r.min.x, r.max.y - r.min.y)
                        }
                    };
                    let quarter = (q.rotation.round() as i64).rem_euclid(180) == 90;
                    let (hx, hy) = if quarter { (sy, sx) } else { (sx, sy) };
                    (if ny.abs() > 0.5 { hy } else { hx }) as f64 / 2.0 + pick
                })
                .unwrap_or(0.0),
            Some("Track") => board
                .tracks()
                .iter()
                .find(|t| on_segment(t.start, t.end, rp))
                .map(|t| t.width as f64 / 2.0 + pick)
                .unwrap_or(0.0),
            _ => 0.0,
        };
        let st = (r.0 + s * start_gap * nx, r.1 + s * start_gap * ny);
        let mut en = (e.0 + s * ext_off * nx, e.1 + s * ext_off * ny);
        if ((en.0 - st.0) * nx + (en.1 - st.1) * ny) * s < 0.0 {
            en = (e.0 - s * ext_off * nx, e.1 - s * ext_off * ny);
        }
        line(st, en, ew);
    }
    let c = |q: (f64, f64)| q.0 * wx + q.1 * wy;
    let (lo, hi) = if c(ends[0]) <= c(ends[1]) {
        (ends[0], ends[1])
    } else {
        (ends[1], ends[0])
    };
    let (c0, c1) = (c(lo), c(hi));
    let at = |cc: f64| (lo.0 + (cc - c0) * wx, lo.1 + (cc - c0) * wy);
    let mid = (c0 + c1) / 2.0;
    let manual = p.get("TEXTPOSITION").map(str::trim) == Some("Manual");
    let t1 = c((num("TEXT1X")? as f64, num("TEXT1Y")? as f64));
    let (l_edge, r_edge) = (t1 - gap, 2.0 * mid - t1 - gap);
    let inside = manual || (c0 < l_edge && l_edge < r_edge && r_edge < c1);
    for (e, dir) in [(lo, 1.0), (hi, -1.0)] {
        let dir = if inside { dir } else { -dir };
        for side in [1.0, -1.0] {
            let q = (
                e.0 + dir * arrow * wx + side * arrow / 3.0 * nx,
                e.1 + dir * arrow * wy + side * arrow / 3.0 * ny,
            );
            line(e, q, aw);
        }
    }
    if manual {
        line(lo, at(mid), lw);
        line(at(mid), hi, lw);
    } else if inside {
        line(lo, at(l_edge), lw);
        line(at(r_edge), hi, lw);
    } else {
        line(at(c0 - arrow_len), lo, lw);
        line(hi, at(c1 + arrow_len), lw);
    }
    let text = dimension_text(p, c1 - c0, manual, inside);
    Some(tr_model::Dimension {
        layer,
        kind: 1,
        lines,
        text,
    })
}

/// Text height of a dimension placed in the editor (2 mm; the style of every corpus dimension – RefEDA's factory
/// default is UNVERIFIED).
const NEW_DIM_TEXT_HEIGHT_MIL: f64 = 78.7402;
/// Width of one character of the Consolas dimension text in TEXTHEIGHT (from the stored Auto text locations of the
/// corpus dimensions of that height: 0.490 … 0.499 – the mean is used to centre a new text on its line; RefEDA keeps
/// the stored along-line location, so this only decides where the new text starts – UNVERIFIED for other heights).
const NEW_DIM_CHAR_WIDTH: f64 = 0.4935;
/// The across-line text box of an Auto dimension text in TEXTHEIGHT (see [`DIM_TEXT_BOX_DELTA`]).
const DIM_TEXT_BOX: f64 = 0.694_830;

/// Layer name of a `Dimensions6` record (`LAYER` / `DIMENSIONLAYER`) – top / bottom copper and the non-copper layers;
/// inner copper layers are not named here (their file id depends on the stack chain).
fn dim_layer_name(l: Layer, copper_count: u8) -> Option<String> {
    Some(match l {
        Layer::Copper(0) => "TOP".into(),
        Layer::Copper(i) if copper_count > 1 && i + 1 == copper_count => "BOTTOM".into(),
        Layer::Overlay(Side::Top) => "TOPOVERLAY".into(),
        Layer::Overlay(Side::Bottom) => "BOTTOMOVERLAY".into(),
        Layer::Paste(Side::Top) => "TOPPASTE".into(),
        Layer::Paste(Side::Bottom) => "BOTTOMPASTE".into(),
        Layer::SolderMask(Side::Top) => "TOPSOLDER".into(),
        Layer::SolderMask(Side::Bottom) => "BOTTOMSOLDER".into(),
        Layer::DrillGuide => "DRILLGUIDE".into(),
        Layer::KeepOut => "KEEPOUT".into(),
        Layer::DrillDrawing => "DRILLDRAWING".into(),
        Layer::MultiLayer => "MULTILAYER".into(),
        Layer::Mechanical(k) if (1..=16).contains(&k) => format!("MECHANICAL{k}"),
        _ => return None,
    })
}

/// A LINEAR dimension placed in the editor (board Place › Dimension › Linear – UX baseline gap 8): measured between
/// the free points `r0` and `r1` along the direction `angle` (degrees: 0 / 180 horizontal, 90 / 270 vertical), its
/// dimension line through `at`. Returns the dimension with the graphics RefEDA generates for it (same rules as for a
/// read dimension, [`dimension_lines`]) and its `Dimensions6` record in the corpus key order (69 keys): the corpus
/// dimension style (10 mil lines, 2 mm Consolas text, mm with 2 decimals, Auto text position, arrows inside – RefEDA's
/// factory defaults are UNVERIFIED), references "NoObject" (free points: the value does not follow moved objects),
/// text centred on the line. `None` for a zero length (KB-0357: two clicks on one point never make a dimension) or a
/// layer the record cannot name (inner copper).
pub fn new_linear_dimension(
    board: &Board,
    layer: Layer,
    r0: Point,
    r1: Point,
    at: Point,
    angle: f64,
) -> Option<(tr_model::Dimension, Vec<(String, String)>)> {
    linear_dimension_record(board, layer, r0, r1, at, angle, None)
}

/// Keys of a linear `Dimensions6` record that follow from its geometry (references, line, angle, text location,
/// bounding rectangle) – every other key is style and stays when a dimension is rotated or follows its objects.
const LINEAR_GEOMETRY_KEYS: [&str; 18] = [
    "LX",
    "LY",
    "HX",
    "HY",
    "X1",
    "Y1",
    "X2",
    "Y2",
    "TEXTX",
    "TEXTY",
    "REFERENCE0POINTX",
    "REFERENCE0POINTY",
    "REFERENCE1POINTX",
    "REFERENCE1POINTY",
    "TEXT1X",
    "TEXT1Y",
    "TEXT1ANGLE",
    "ANGLE",
];

/// Core of [`new_linear_dimension`]: the record of a linear dimension between `r0` and `r1` along `angle` with its
/// line through `at`. With `base` (the record of an existing dimension) every style key of `base` is kept and only
/// the [`LINEAR_GEOMETRY_KEYS`] are generated (QUEUE Q-076: Rotation in Properties, associative dimensions that
/// follow their objects). The text is centred on the line along the line's reading direction (0° … 90° … < 180°):
/// for the axis directions exactly as before; for other angles the text angle = that direction (UNVERIFIED – the
/// corpus holds 0° and 90° dimensions only).
fn linear_dimension_record(
    board: &Board,
    layer: Layer,
    r0: Point,
    r1: Point,
    at: Point,
    angle: f64,
    base: Option<&[(String, String)]>,
) -> Option<(tr_model::Dimension, Vec<(String, String)>)> {
    use crate::pcbwrite::{mil_text, rot_text};
    let cc = board.copper_count();
    let lname = dim_layer_name(layer, cc)?;
    let a = angle.rem_euclid(360.0);
    let (ux, uy) = (a.to_radians().cos(), a.to_radians().sin());
    let (nx, ny) = (-uy, ux);
    let (wx, wy) = if ux + uy > 0.0 { (ux, uy) } else { (-ux, -uy) };
    let f = |p: Point| (p.x as f64, p.y as f64);
    let (p0, p1, pa) = (f(r0), f(r1), f(at));
    let len = ((p1.0 - p0.0) * ux + (p1.1 - p0.1) * uy).abs();
    if len < tr_model::units::mm(0.001) as f64 {
        return None;
    }
    let off = pa.0 * nx + pa.1 * ny;
    let proj = |p: (f64, f64)| {
        let d = off - (p.0 * nx + p.1 * ny);
        (p.0 + d * nx, p.1 + d * ny)
    };
    let (e0, e1) = (proj(p0), proj(p1));
    let snap = |v: f64| from_refeda(to_refeda(v.round() as Coord));
    let pt = |q: (f64, f64)| Point::new(snap(q.0), snap(q.1));
    let c = |q: (f64, f64)| q.0 * wx + q.1 * wy;
    let lo = if c(e0) <= c(e1) { e0 } else { e1 };
    let mid_c = (c(e0) + c(e1)) / 2.0;
    let h = base
        .and_then(|r| r.iter().find(|(k, _)| k == "TEXTHEIGHT"))
        .map(|(_, v)| length(v) as f64)
        .filter(|v| *v > 0.0)
        .unwrap_or(mil(NEW_DIM_TEXT_HEIGHT_MIL) as f64);
    let text = format!(
        "{}mm",
        dim_value_string(len / tr_model::units::UNITS_PER_MM as f64, 2)
    );
    // the text runs along w; its up direction is w turned 90° (+y unrotated, -x at 90°); the stored location sits
    // half a box below the line
    let text_rot = (wy.atan2(wx).to_degrees() * 1000.0).round() / 1000.0;
    let text_rot = text_rot.rem_euclid(360.0);
    let (upx, upy) = (-wy, wx);
    let along = |cc: f64| (lo.0 + (cc - c(lo)) * wx, lo.1 + (cc - c(lo)) * wy);
    let t1_for = |half_w: f64| {
        let t_on = along(mid_c - half_w);
        pt((
            t_on.0 - DIM_TEXT_BOX / 2.0 * h * upx,
            t_on.1 - DIM_TEXT_BOX / 2.0 * h * upy,
        ))
    };
    let mut half_w = NEW_DIM_CHAR_WIDTH * text.chars().count() as f64 * h / 2.0;
    let m = |v: Coord| mil_text(v);
    let mid = along(mid_c);
    let (x1, x2, tm, t1p) = (pt(e0), pt(e1), pt(mid), t1_for(half_w));
    let mut rec: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| rec.push((k.to_string(), v));
    for (k, v) in [
        ("SELECTION", "FALSE"),
        ("LAYER", lname.as_str()),
        ("LOCKED", "FALSE"),
        ("POLYGONOUTLINE", "FALSE"),
        ("USERROUTED", "TRUE"),
        ("KEEPOUT", "FALSE"),
        ("UNIONINDEX", "0"),
        ("PRIMITIVELOCK", "TRUE"),
        ("DIMENSIONLAYER", lname.as_str()),
        ("DIMENSIONLOCKED", "FALSE"),
        ("OBJECTID", "13"),
        ("DIMENSIONKIND", "1"),
        ("DRCERROR", "FALSE"),
        ("VINDEXFORSAVE", "0"),
    ] {
        put(k, v.to_string());
    }
    for k in ["LX", "LY", "HX", "HY"] {
        put(k, "0mil".into());
    }
    put("X1", m(x1.x));
    put("Y1", m(x1.y));
    put("X2", m(x2.x));
    put("Y2", m(x2.y));
    put("TEXTX", m(tm.x));
    put("TEXTY", m(tm.y));
    for (k, v) in [
        ("HEIGHT", "10mil"),
        ("LINEWIDTH", "10mil"),
        ("TEXTHEIGHT", "78.7402mil"),
        ("TEXTWIDTH", "6mil"),
        ("FONT", "DEFAULT"),
        ("STYLE", "None"),
        ("TEXTLINEWIDTH", "6mil"),
        ("TEXTPOSITION", "Auto"),
        ("TEXTGAP", "10mil"),
        ("TEXTFORMAT", "10"),
        ("TEXTDIMENSIONUNIT", "Millimeters"),
        ("TEXTPRECISION", "2"),
        ("TEXTPREFIX", ""),
        ("TEXTSUFFIX", "mm"),
        ("TEXTPREFIXUNIV", ""),
        ("TEXTSUFFIXUNIV", "109,109"),
        ("ARROWSIZE", "47.2441mil"),
        ("ARROWLINEWIDTH", "10mil"),
        ("ARROWLENGTH", "100mil"),
        ("ARROWPOSITION", "Inside"),
        ("EXTENSIONOFFSET", "10mil"),
        ("EXTENSIONLINEWIDTH", "10mil"),
        ("EXTENSIONPICKGAP", "10mil"),
        ("REFERENCES_COUNT", "2"),
    ] {
        put(k, v.to_string());
    }
    for (k, r) in [(0, r0), (1, r1)] {
        put(&format!("REFERENCE{k}PRIM"), "-1".into());
        put(&format!("REFERENCE{k}OBJECTID"), "-1".into());
        put(&format!("REFERENCE{k}OBJECTSTRING"), "NoObject".into());
        put(&format!("REFERENCE{k}POINTX"), m(r.x));
        put(&format!("REFERENCE{k}POINTY"), m(r.y));
        put(&format!("REFERENCE{k}ANCHOR"), "-1".into());
    }
    put("TEXT1X", m(t1p.x));
    put("TEXT1Y", m(t1p.y));
    put("TEXT1ANGLE", rot_text(text_rot));
    for (k, v) in [
        ("TEXT1MIRROR", "FALSE"),
        ("USETTFONTS", "TRUE"),
        ("BOLD", "FALSE"),
        ("ITALIC", "FALSE"),
        ("FONTNAME", "Consolas"),
    ] {
        put(k, v.to_string());
    }
    put("ANGLE", rot_text(a));
    let set = |rec: &mut Vec<(String, String)>, k: &str, v: String| match rec
        .iter_mut()
        .find(|(kk, _)| kk == k)
    {
        Some(e) => e.1 = v,
        None => rec.push((k.to_string(), v)),
    };
    if let Some(base) = base {
        // an existing dimension: its style stays, the geometry is the one generated here
        let mut merged = base.to_vec();
        for k in LINEAR_GEOMETRY_KEYS {
            if let Some((_, v)) = rec.iter().find(|(kk, _)| kk == k) {
                set(&mut merged, k, v.clone());
            }
        }
        rec = merged;
        // its own value text (unit, precision, prefix / suffix) decides the width the text is centred with
        let g = dimension_lines(&Props(rec.clone()), &editor_copper(board), board)?;
        let bp = Props(base.to_vec());
        let manual = bp.get("TEXTPOSITION").map(str::trim) == Some("Manual");
        let base_pt =
            |kx: &str, ky: &str| Some(Point::new(length(bp.get(kx)?), length(bp.get(ky)?)));
        if let Some(t) = &g.text {
            half_w = NEW_DIM_CHAR_WIDTH * t.text.chars().count() as f64 * h / 2.0;
            // QUEUE Q-131: a Manual text (moved by its handle) keeps its place relative to the line's middle – it
            // moves as far as the middle (TEXTX / TEXTY) moved; an Auto text is centred again
            let t1 = match (
                manual,
                base_pt("TEXT1X", "TEXT1Y"),
                base_pt("TEXTX", "TEXTY"),
            ) {
                (true, Some(t0), Some(m0)) => {
                    pt(((t0.x + tm.x - m0.x) as f64, (t0.y + tm.y - m0.y) as f64))
                }
                _ => t1_for(half_w),
            };
            set(&mut rec, "TEXT1X", m(t1.x));
            set(&mut rec, "TEXT1Y", m(t1.y));
        }
    }
    let dim = dimension_lines(&Props(rec.clone()), &editor_copper(board), board)?;
    // bounding rectangle: the generated lines (with their widths) and the text box
    let (mut lx, mut ly, mut hx, mut hy) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    let mut grow = |p: Point, r: Coord| {
        lx = lx.min(p.x - r);
        ly = ly.min(p.y - r);
        hx = hx.max(p.x + r);
        hy = hy.max(p.y + r);
    };
    for l in &dim.lines {
        grow(l.start, l.width / 2);
        grow(l.end, l.width / 2);
    }
    if let Some(t) = &dim.text {
        let (tw, th) = (
            (2.0 * half_w) as Coord as f64,
            (DIM_TEXT_BOX * h) as Coord as f64,
        );
        for (sw, su) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let dx = (sw * tw * wx + su * th * upx).round() as Coord;
            let dy = (sw * tw * wy + su * th * upy).round() as Coord;
            grow(Point::new(t.position.x + dx, t.position.y + dy), 0);
        }
    }
    for (k, v) in [("LX", lx), ("LY", ly), ("HX", hx), ("HY", hy)] {
        if let Some(e) = rec.iter_mut().find(|(kk, _)| kk == k) {
            e.1 = m(snap(v as f64));
        }
    }
    Some((dim, rec))
}

/// Layer, reference points, a point of the dimension line (X1 / Y1) and the angle of a linear `Dimensions6` record.
fn linear_geometry(
    board: &Board,
    rec: &[(String, String)],
) -> Option<(Layer, [Point; 2], Point, f64)> {
    let p = Props(rec.to_vec());
    if p.get("DIMENSIONKIND").map(str::trim) != Some("1") {
        return None;
    }
    let layer = layer_by_name(p.get("LAYER")?, &editor_copper(board))?;
    let pt = |kx: &str, ky: &str| Some(Point::new(length(p.get(kx)?), length(p.get(ky)?)));
    let refs = [
        pt("REFERENCE0POINTX", "REFERENCE0POINTY")?,
        pt("REFERENCE1POINTX", "REFERENCE1POINTY")?,
    ];
    Some((layer, refs, pt("X1", "Y1")?, float(p.get("ANGLE"))))
}

/// Properties › Rotation of a linear dimension (QUEUE Q-076, P-pcb-0416): the dimension at `index` measured along
/// `angle` (degrees) between the same reference points, its line kept at the same distance from their middle, every
/// style key kept. `None` for a dimension without a record, of another kind, or with no length along `angle`.
pub fn rotate_linear_dimension(
    board: &Board,
    index: usize,
    angle: f64,
) -> Option<(tr_model::Dimension, Vec<(String, String)>)> {
    let rec = dimension_record_now(board, index)?;
    let (layer, [r0, r1], x1, a0) = linear_geometry(board, &rec)?;
    let f = |p: Point| (p.x as f64, p.y as f64);
    let mid = ((f(r0).0 + f(r1).0) / 2.0, (f(r0).1 + f(r1).1) / 2.0);
    let n = |a: f64| (-a.to_radians().sin(), a.to_radians().cos());
    let (n0, n1) = (n(a0), n(angle));
    let off = (f(x1).0 - mid.0) * n0.0 + (f(x1).1 - mid.1) * n0.1;
    let at = Point::new(
        (mid.0 + off * n1.0).round() as Coord,
        (mid.1 + off * n1.1).round() as Coord,
    );
    linear_dimension_record(board, layer, r0, r1, at, angle, Some(&rec))
}

/// A dimension regenerated by an edit of its references (QUEUE Q-113): dimension, record, still associative.
pub type ReshapedDimension = (tr_model::Dimension, Vec<(String, String)>, bool);

/// The editing handles of a LINEAR dimension (QUEUE Q-113, P-pcb-0415): its two reference points (handles C / D of
/// the reference documentation), a point on its dimension line (handle A – dragging it moves the line and the
/// centred text, the extension lines grow / shrink), the measuring direction and which reference is attached to an
/// object (`REFERENCEnOBJECTSTRING` other than NoObject). `None` for another kind or a dimension without a record.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearHandles {
    pub refs: [Point; 2],
    pub line: Point,
    pub angle: f64,
    pub attached: [bool; 2],
    /// QUEUE Q-131: the middle of the value text (the text-only handle; `None` without a text).
    pub text: Option<Point>,
}

/// QUEUE Q-131: the middle of a dimension's value text – its location (lower left) plus half the text's width along
/// its direction and half its box across it (width from the Consolas character width the editor centres with).
pub fn dim_text_center(t: &tr_model::DimText) -> Point {
    let h = t.height as f64;
    let w = NEW_DIM_CHAR_WIDTH * t.text.chars().count() as f64 * h;
    let (s, c) = t.rotation.to_radians().sin_cos();
    let (ax, ay) = (w / 2.0, DIM_TEXT_BOX * h / 2.0);
    Point::new(
        t.position.x + (ax * c - ay * s).round() as Coord,
        t.position.y + (ax * s + ay * c).round() as Coord,
    )
}

pub fn linear_handles(board: &Board, index: usize) -> Option<LinearHandles> {
    let rec = dimension_record_now(board, index)?;
    let (_, refs, x1, angle) = linear_geometry(board, &rec)?;
    let p = Props(rec);
    let att = |k: usize| {
        p.get(&format!("REFERENCE{k}OBJECTSTRING"))
            .map(str::trim)
            .is_some_and(|v| !v.is_empty() && v != "NoObject")
    };
    // the middle of the dimension line: the point of the line between the projections of the two references
    let (ux, uy) = (angle.to_radians().cos(), angle.to_radians().sin());
    let (nx, ny) = (-uy, ux);
    let off = x1.x as f64 * nx + x1.y as f64 * ny;
    let mid = (
        (refs[0].x + refs[1].x) as f64 / 2.0,
        (refs[0].y + refs[1].y) as f64 / 2.0,
    );
    let d = off - (mid.0 * nx + mid.1 * ny);
    let line = Point::new(
        (mid.0 + d * nx).round() as Coord,
        (mid.1 + d * ny).round() as Coord,
    );
    let text = dimension_lines(&p, &editor_copper(board), board)
        .and_then(|d| d.text)
        .map(|t| dim_text_center(&t));
    Some(LinearHandles {
        refs,
        line,
        angle,
        attached: [att(0), att(1)],
        text,
    })
}

/// What a reference of a linear dimension is attached to (QUEUE Q-113): a pad or a track end / a point of a track, in
/// the record form of the corpus' associative dimensions (`OBJECTID` 2 = pad, 4 = track; `PRIM` = the record index in
/// Pads6 / Tracks6 = the board's own order the writer keeps; `ANCHOR` 1 for a pad, 1 / 2 / 0 for a track's start / end /
/// another point – the meaning of 0 is UNVERIFIED). `None` = a free point (NoObject).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimAttach {
    Pad { index: usize },
    Track { index: usize, anchor: u8 },
}

/// The object a reference dropped at `p` attaches to (within `tol`): the nearest pad centre (its point becomes the
/// pad's centre), else a track end (the end), else a point on a track (the point). Free pads and tracks of the board.
pub fn dim_attach_at(board: &Board, p: Point, tol: Coord) -> Option<(DimAttach, Point)> {
    let d = |a: Point| ((a.x - p.x) as f64).hypot((a.y - p.y) as f64);
    let tol = tol as f64;
    if let Some((i, q)) = board
        .pads()
        .iter()
        .enumerate()
        .filter(|(_, q)| d(q.position) <= tol)
        .min_by(|a, b| d(a.1.position).total_cmp(&d(b.1.position)))
    {
        return Some((DimAttach::Pad { index: i }, q.position));
    }
    let mut best: Option<(f64, DimAttach, Point)> = None;
    for (i, t) in board.tracks().iter().enumerate() {
        for (anchor, e) in [(1u8, t.start), (2u8, t.end)] {
            let dd = d(e);
            if dd <= tol && best.as_ref().is_none_or(|b| dd < b.0) {
                best = Some((dd, DimAttach::Track { index: i, anchor }, e));
            }
        }
    }
    if let Some((_, a, e)) = best {
        return Some((a, e));
    }
    for (i, t) in board.tracks().iter().enumerate() {
        let (ax, ay) = (t.start.x as f64, t.start.y as f64);
        let (bx, by) = (t.end.x as f64, t.end.y as f64);
        let (vx, vy) = (bx - ax, by - ay);
        let l2 = vx * vx + vy * vy;
        if l2 <= 0.0 {
            continue;
        }
        let u = (((p.x as f64 - ax) * vx + (p.y as f64 - ay) * vy) / l2).clamp(0.0, 1.0);
        let q = Point::new(
            (ax + u * vx).round() as Coord,
            (ay + u * vy).round() as Coord,
        );
        if d(q) <= tol.max(t.width as f64 / 2.0) {
            return Some((
                DimAttach::Track {
                    index: i,
                    anchor: 0,
                },
                q,
            ));
        }
    }
    None
}

/// A linear dimension reshaped by its handles (QUEUE Q-113): the dimension at `index` measured between `refs` along
/// its own direction with its line through `line`, every style key kept; each reference attached as `attach` says
/// (`None` = detached, a free point that no longer follows an object). Returns the dimension, its record and whether
/// it is still associative. `None` for a dimension without a record, of another kind or with no length.
pub fn reshape_linear_dimension(
    board: &Board,
    index: usize,
    refs: [Point; 2],
    line: Point,
    attach: [Option<DimAttach>; 2],
) -> Option<ReshapedDimension> {
    reshape_linear_dimension_at(board, index, refs, line, attach, None)
}

/// QUEUE Q-131 (reference: "Linear A/B text position"): the value text of the linear dimension at `index` moved by its
/// handle so that its middle stands at `center` – the record says Text Position Manual (`TEXTPOSITION=Manual`; the
/// stored word is the reader's – RefEDA's own key value UNVERIFIED, no oracle lane) with the text location TEXT1X /
/// TEXT1Y; the dimension line is then drawn whole (split at its middle, arrows inside). Everything else stays.
pub fn move_linear_dimension_text(
    board: &Board,
    index: usize,
    center: Point,
) -> Option<ReshapedDimension> {
    let rec = dimension_record_now(board, index)?;
    linear_geometry(board, &rec)?;
    let d0 = dimension_lines(&Props(rec.clone()), &editor_copper(board), board)?;
    let t0 = d0.text.as_ref()?;
    let c0 = dim_text_center(t0);
    let q = |v: Coord| from_refeda(to_refeda(v));
    let at = Point::new(
        q(t0.position.x + center.x - c0.x),
        q(t0.position.y + center.y - c0.y),
    );
    let mut r = rec;
    let set = |rec: &mut Vec<(String, String)>, k: &str, v: String| match rec
        .iter_mut()
        .find(|(kk, _)| kk == k)
    {
        Some(e) => e.1 = v,
        None => rec.push((k.to_string(), v)),
    };
    set(&mut r, "TEXTPOSITION", "Manual".into());
    set(&mut r, "TEXT1X", crate::pcbwrite::mil_text(at.x));
    set(&mut r, "TEXT1Y", crate::pcbwrite::mil_text(at.y));
    let d = dimension_lines(&Props(r.clone()), &editor_copper(board), board)?;
    Some((d, r, board.dimension_is_associative(index)))
}

/// QUEUE Q-131 (reference: "non-referenced Linear … can rotate while dragging handles"): the direction a FREE linear
/// dimension (no reference attached) takes when reference `k` is dragged to `to` while the other one stays: along the
/// line from the other reference to `to`, turned by 180° when that keeps it closer to the old direction `angle0` (the
/// dimension does not flip over); its line keeps its distance from the fixed reference. Returns (angle in degrees on
/// 0.001°, a point of the new line); `None` when the two points coincide.
pub fn turned_free_linear(h: &LinearHandles, k: usize, to: Point) -> Option<(f64, Point)> {
    let fixed = h.refs[1 - k.min(1)];
    let (dx, dy) = ((to.x - fixed.x) as f64, (to.y - fixed.y) as f64);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return None;
    }
    let (mut ux, mut uy) = (dx / len, dy / len);
    let (u0x, u0y) = (h.angle.to_radians().cos(), h.angle.to_radians().sin());
    if ux * u0x + uy * u0y < 0.0 {
        ux = -ux;
        uy = -uy;
    }
    // the old line's signed distance from the fixed reference (along the old normal) is kept along the new normal
    let off = (h.line.x - fixed.x) as f64 * -u0y + (h.line.y - fixed.y) as f64 * u0x;
    let (nx, ny) = (-uy, ux);
    let angle = ((uy.atan2(ux).to_degrees() * 1000.0).round() / 1000.0).rem_euclid(360.0);
    let line = Point::new(
        (fixed.x as f64 + off * nx).round() as Coord,
        (fixed.y as f64 + off * ny).round() as Coord,
    );
    Some((angle, line))
}

/// [`reshape_linear_dimension`] measured along `angle` (degrees) instead of the dimension's own direction (QUEUE
/// Q-131: a free dimension turned by its reference handles).
pub fn reshape_linear_dimension_at(
    board: &Board,
    index: usize,
    refs: [Point; 2],
    line: Point,
    attach: [Option<DimAttach>; 2],
    angle: Option<f64>,
) -> Option<ReshapedDimension> {
    let rec = dimension_record_now(board, index)?;
    let (layer, _, _, a0) = linear_geometry(board, &rec)?;
    let mut rec2 = rec.clone();
    if let Some(a) = angle {
        if let Some(e) = rec2.iter_mut().find(|(k, _)| k == "ANGLE") {
            e.1 = crate::pcbwrite::rot_text(a);
        }
    }
    let angle = angle.unwrap_or(a0);
    let (d, mut r) =
        linear_dimension_record(board, layer, refs[0], refs[1], line, angle, Some(&rec2))?;
    attach_refs(&mut r, &attach);
    let assoc = attach.iter().any(Option::is_some);
    let d = dimension_lines(&Props(r.clone()), &editor_copper(board), board).unwrap_or(d);
    Some((d, r, assoc))
}

/// The reference keys of a linear dimension record as `attach` says (`None` = NoObject).
fn attach_refs(r: &mut Vec<(String, String)>, attach: &[Option<DimAttach>; 2]) {
    let set = |rec: &mut Vec<(String, String)>, k: String, v: String| match rec
        .iter_mut()
        .find(|(kk, _)| *kk == k)
    {
        Some(e) => e.1 = v,
        None => rec.push((k, v)),
    };
    for (k, a) in attach.iter().enumerate() {
        let (obj, id, prim, anchor) = match a {
            None => (
                "NoObject",
                "-1".to_string(),
                "-1".to_string(),
                "-1".to_string(),
            ),
            Some(DimAttach::Pad { index }) => ("Pad", "2".into(), index.to_string(), "1".into()),
            Some(DimAttach::Track { index, anchor }) => {
                ("Track", "4".into(), index.to_string(), anchor.to_string())
            }
        };
        set(r, format!("REFERENCE{k}OBJECTSTRING"), obj.into());
        set(r, format!("REFERENCE{k}OBJECTID"), id);
        set(r, format!("REFERENCE{k}PRIM"), prim);
        set(r, format!("REFERENCE{k}ANCHOR"), anchor);
    }
}

/// The references of a linear dimension that point at a pad / track of `ids` (QUEUE Q-113 delete prompt): for every
/// associative dimension, the indices of its references attached to one of the objects about to be deleted (found
/// as the follow-up does: a pad near the reference point, a track through it).
pub fn dims_referencing(board: &Board, ids: &[tr_model::ObjectId]) -> Vec<(usize, Vec<usize>)> {
    let near = |a: Point, b: Point| (a.x - b.x).abs() <= 25_400 && (a.y - b.y).abs() <= 25_400;
    let mut out = Vec::new();
    for k in 0..board.dimensions().len() {
        if !board.dimension_is_associative(k) {
            continue;
        }
        let Some(rec) = dimension_record_now(board, k) else {
            continue;
        };
        let Some((_, refs, _, _)) = linear_geometry(board, &rec) else {
            continue;
        };
        let p = Props(rec.clone());
        let mut hit = Vec::new();
        for (r, rp) in refs.iter().enumerate() {
            let obj = p
                .get(&format!("REFERENCE{r}OBJECTSTRING"))
                .map(str::trim)
                .unwrap_or("");
            let referenced = match obj {
                "Pad" => board.pads().iter().any(|q| {
                    near(q.position, *rp) && ids.contains(&tr_model::ObjectId::from(q.id))
                }),
                "Track" => board.tracks().iter().any(|t| {
                    (near(t.start, *rp) || near(t.end, *rp) || on_segment(t.start, t.end, *rp))
                        && ids.contains(&tr_model::ObjectId::from(t.id))
                }),
                _ => false,
            };
            if referenced {
                hit.push(r);
            }
        }
        if !hit.is_empty() {
            out.push((k, hit));
        }
    }
    out
}

/// The record of the dimension at `index` with the references `refs` detached (NoObject; the points stay): the
/// "No" of the delete prompt (QUEUE Q-113) – the dimension stays, measuring its last points.
pub fn detach_dimension_refs(
    board: &Board,
    index: usize,
    refs: &[usize],
) -> Option<ReshapedDimension> {
    let rec = dimension_record_now(board, index)?;
    let mut r = rec.clone();
    for k in refs {
        for (key, v) in [
            ("OBJECTSTRING", "NoObject"),
            ("OBJECTID", "-1"),
            ("PRIM", "-1"),
            ("ANCHOR", "-1"),
        ] {
            let key = format!("REFERENCE{k}{key}");
            if let Some(e) = r.iter_mut().find(|(kk, _)| *kk == key) {
                e.1 = v.to_string();
            }
        }
    }
    let p = Props(r.clone());
    let assoc = (0..2).any(|k| {
        p.get(&format!("REFERENCE{k}OBJECTSTRING"))
            .map(str::trim)
            .is_some_and(|v| !v.is_empty() && v != "NoObject")
    });
    let d = dimension_lines(&p, &editor_copper(board), board)?;
    Some((d, r, assoc))
}

/// A dimension regenerated by [`follow_associative`]: index into `Board::dimensions`, dimension, record.
pub type FollowedDimension = (usize, tr_model::Dimension, Vec<(String, String)>);

/// Associative dimensions follow their objects (QUEUE Q-076, P-pcb-0415): for every linear dimension of `before`
/// whose references name a pad or a track (`REFERENCEnOBJECTSTRING` Pad / Track) that `after` holds at another
/// place, the dimension regenerated on `after` – each reference point shifted with its object (a pad by its
/// centre's move; a track by the move of the end the point sits on, else of its start), the dimension line kept
/// where it was (RefEDA: the text follows in its alignment plane, the extension lines stretch), every style key and
/// the references themselves kept. Result: (index into `Board::dimensions`, dimension, record) – for
/// `Board::replace_dimension` in the step of the edit. Empty when the dimension lists differ in length.
pub fn follow_associative(before: &Board, after: &Board) -> Vec<FollowedDimension> {
    let n = before.dimensions().len();
    if after.dimensions().len() != n {
        return Vec::new();
    }
    let near = |a: Point, b: Point| (a.x - b.x).abs() <= 25_400 && (a.y - b.y).abs() <= 25_400;
    let add = |p: Point, a: Point, b: Point| Point::new(p.x + a.x - b.x, p.y + a.y - b.y);
    let mut out = Vec::new();
    for k in 0..n {
        if !before.dimension_is_associative(k) {
            continue;
        }
        let Some(rec) = dimension_record_now(before, k) else {
            continue;
        };
        let Some((_, refs, x1, angle)) = linear_geometry(before, &rec) else {
            continue;
        };
        let p = Props(rec.clone());
        let mut moved = refs;
        for (r, rp) in refs.iter().enumerate() {
            let obj = p
                .get(&format!("REFERENCE{r}OBJECTSTRING"))
                .map(str::trim)
                .unwrap_or("");
            let np = match obj {
                "Pad" => before
                    .pads()
                    .iter()
                    .filter(|q| near(q.position, *rp))
                    .min_by_key(|q| (q.position.x - rp.x).abs() + (q.position.y - rp.y).abs())
                    .and_then(|q| {
                        let a = after.pads().get(q.id)?;
                        Some(add(*rp, a.position, q.position))
                    }),
                "Track" => before
                    .tracks()
                    .iter()
                    .find(|t| {
                        near(t.start, *rp) || near(t.end, *rp) || on_segment(t.start, t.end, *rp)
                    })
                    .and_then(|t| {
                        let a = after.tracks().get(t.id)?;
                        Some(if near(t.end, *rp) && !near(t.start, *rp) {
                            add(*rp, a.end, t.end)
                        } else {
                            add(*rp, a.start, t.start)
                        })
                    }),
                _ => None,
            };
            if let Some(np) = np {
                moved[r] = np;
            }
        }
        if moved == refs {
            continue;
        }
        let Some((layer, ..)) = linear_geometry(after, &rec) else {
            continue;
        };
        if let Some((d, r)) =
            linear_dimension_record(after, layer, moved[0], moved[1], x1, angle, Some(&rec))
        {
            out.push((k, d, r));
        }
    }
    out
}

/// Copper layer ids of a `Dimensions6` record name (TOP / BOTTOM) for a dimension generated in the editor.
fn editor_copper(board: &Board) -> HashMap<u8, u8> {
    [(1u8, 0u8), (32u8, board.copper_count().saturating_sub(1))]
        .into_iter()
        .collect()
}

/// `Dimensions6` layer name of `l` (`LAYER` / `DIMENSIONLAYER` of a dimension record); `None` for an inner copper
/// layer (its file id depends on the stack chain) and layers a dimension cannot sit on.
pub fn dimension_layer_name(board: &Board, l: Layer) -> Option<String> {
    dim_layer_name(l, board.copper_count())
}

/// The `Dimensions6` record that generates the dimension at `index` as the editor shows it now: its editor record
/// (added in the editor) or the record read from the file, with the coordinate keys shifted by a move made since.
/// `None` for a dimension without a record or of a kind / layer the generator does not handle (QUEUE Q-024).
pub fn dimension_record_now(board: &Board, index: usize) -> Option<Vec<(String, String)>> {
    let d = board.dimensions().get(index)?;
    let mut rec = board
        .dimension_record(index)
        .or_else(|| board.dimension_file_record(index))?
        .to_vec();
    let g = dimension_lines(&Props(rec.clone()), &editor_copper(board), board)?;
    if &g != d {
        let sh = crate::pcbwrite::dimension_translation(&g, d)?;
        crate::pcbwrite::shift_dimension_record(&mut rec, sh);
    }
    Some(rec)
}

/// Properties edit of a linear dimension (QUEUE Q-024, P-pcb-0416): the record of the dimension at `index` as it is
/// now ([`dimension_record_now`]) with `changes` (key → value; a missing key is appended) and the graphics generated
/// from that record. `None` when the dimension has no record, or the edited record makes no dimension. The text
/// location keys (TEXT1X / TEXT1Y) are kept: RefEDA keeps the stored along-line location of an Auto text too.
pub fn edit_dimension(
    board: &Board,
    index: usize,
    changes: &[(String, String)],
) -> Option<(tr_model::Dimension, Vec<(String, String)>)> {
    let mut rec = dimension_record_now(board, index)?;
    for (k, v) in changes {
        match rec.iter_mut().find(|(kk, _)| kk == k) {
            Some(e) => e.1 = v.clone(),
            None => rec.push((k.clone(), v.clone())),
        }
    }
    let d = dimension_lines(&Props(rec.clone()), &editor_copper(board), board)?;
    Some((d, rec))
}

/// A length as a dimension record writes it (`12.3456mil`, the file's 0.0001 mil resolution).
pub fn dimension_length_text(c: Coord) -> String {
    crate::pcbwrite::mil_text(c)
}

/// The unit names of `TEXTDIMENSIONUNIT` the dimension text generator knows, with the suffix the unit change in
/// Properties writes when the old suffix was the old unit's (UNVERIFIED: RefEDA's own suffix per unit; the corpus
/// holds Millimeters / `mm` and Mils / empty only).
pub const DIMENSION_UNITS: [(&str, &str); 5] = [
    ("Millimeters", "mm"),
    ("Mils", "mil"),
    ("Inches", "in"),
    ("Centimeters", "cm"),
    ("Meters", "m"),
];

/// Changes for a new dimension text prefix / suffix (`key` = `TEXTPREFIX` / `TEXTSUFFIX`): the text and its
/// `…UNIV` twin (character codes, comma separated – corpus `TEXTSUFFIX=mm` ↔ `TEXTSUFFIXUNIV=109,109`). `None` for
/// text the record cannot hold (`|`, NUL or characters beyond Latin-1).
pub fn dimension_affix_changes(key: &str, text: &str) -> Option<Vec<(String, String)>> {
    if text
        .chars()
        .any(|c| matches!(c, '|' | '\0') || c as u32 > 0xFF)
    {
        return None;
    }
    let univ = text
        .chars()
        .map(|c| (c as u32).to_string())
        .collect::<Vec<_>>()
        .join(",");
    Some(vec![
        (key.to_string(), text.to_string()),
        (format!("{key}UNIV"), univ),
    ])
}

/// Changes for a new `TEXTDIMENSIONUNIT` of the record `rec`: the unit, and the suffix moved to the new unit's when
/// it was the old unit's (see [`DIMENSION_UNITS`]).
pub fn dimension_unit_changes(rec: &[(String, String)], unit: &str) -> Vec<(String, String)> {
    let get = |k: &str| rec.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.trim());
    let mut out = vec![("TEXTDIMENSIONUNIT".to_string(), unit.to_string())];
    let old = get("TEXTDIMENSIONUNIT").unwrap_or("Millimeters");
    let suffix_of = |u: &str| {
        DIMENSION_UNITS
            .iter()
            .find(|(n, _)| *n == u)
            .map(|(_, s)| *s)
    };
    if let (Some(os), Some(ns)) = (suffix_of(old), suffix_of(unit)) {
        if get("TEXTSUFFIX") == Some(os) && os != ns {
            out.extend(dimension_affix_changes("TEXTSUFFIX", ns).unwrap_or_default());
        }
    }
    out
}

/// Auto-placed TrueType dimension texts: RefEDA reports the text location shifted across the dimension line from the
/// stored TEXT1X / TEXT1Y by a fixed fraction of TEXTHEIGHT – half of it towards the text's top for a text between
/// the arrows, all of it towards the bottom for a text outside them. Reading: the stored location places a text box
/// of 0.694830 × TEXTHEIGHT (centred on the line inside, one box height above it outside), the reported one a box of
/// 0.559857 × TEXTHEIGHT; the difference is this constant. Measured from the RefEDA lane's board dump of a corpus board
/// (18 Auto texts of several heights, each to ±2 file units). A purely line-based rule (box centred on
/// the line) misses one of the 18 by 5 µm, because its stored location already sits that far off – so the stored
/// across-line offset is kept. Stroke-font dimension texts have no corpus instance: the same rule is applied, unproven.
const DIM_TEXT_BOX_DELTA: f64 = 0.134_965_4;

/// Decimal string of a dimension value with `prec` decimals and `.` as separator (RefEDA follows the OS locale there).
/// The value is first rounded to 5 decimals, then half-up to `prec` (RefEDA rounds a span just below a half step up – a single binary
/// rounding would round it down; one corpus instance).
fn dim_value_string(v: f64, prec: usize) -> String {
    let fine = (v.abs() * 1e5).round() as i128;
    let prec = prec.min(5) as u32;
    let step = 10i128.pow(5 - prec);
    let q = (fine + step / 2) / step;
    let neg = v < 0.0 && q != 0;
    let scale = 10i128.pow(prec);
    let (int, frac) = (q / scale, q % scale);
    let sign = if neg { "-" } else { "" };
    if prec == 0 {
        format!("{sign}{int}")
    } else {
        format!("{sign}{int}.{frac:0w$}", w = prec as usize)
    }
}

/// The text RefEDA generates for a linear dimension of length `len` (model units):
/// - string = TEXTPREFIX + length in TEXTDIMENSIONUNIT with TEXTPRECISION decimals + TEXTSUFFIX (the suffix holds the
///   unit when RefEDA shows one; TEXTFORMAT 10 is the only corpus value);
/// - Manual: the location is TEXT1X / TEXT1Y as stored;
/// - Auto: along the line the location is TEXT1's (RefEDA keeps the stored value there – recomputing it would need the
///   TrueType ink widths); across the line it moves by [`DIM_TEXT_BOX_DELTA`] × TEXTHEIGHT: half of it towards the
///   text's top when the text sits between the arrows, all of it towards the bottom otherwise;
/// - rotation TEXT1ANGLE, height TEXTHEIGHT, font FONTNAME when USETTFONTS, else the stroke font (TEXTLINEWIDTH).
fn dimension_text(p: &Props, len: f64, manual: bool, inside: bool) -> Option<tr_model::DimText> {
    let num = |k: &str| p.get(k).map(length);
    let per_unit = match p.get("TEXTDIMENSIONUNIT").map(str::trim) {
        Some("Mils") => tr_model::units::UNITS_PER_MIL as f64,
        Some("Inches") => tr_model::units::UNITS_PER_INCH as f64,
        Some("Centimeters") => 10.0 * tr_model::units::UNITS_PER_MM as f64,
        Some("Meters") => 1000.0 * tr_model::units::UNITS_PER_MM as f64,
        _ => tr_model::units::UNITS_PER_MM as f64,
    };
    let prec = p
        .get("TEXTPRECISION")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(2)
        .min(12);
    let text = format!(
        "{}{}{}",
        p.get("TEXTPREFIX").unwrap_or(""),
        dim_value_string(len / per_unit, prec),
        p.get("TEXTSUFFIX").unwrap_or("")
    );
    let height = num("TEXTHEIGHT")?;
    let rotation = float(p.get("TEXT1ANGLE"));
    let t1 = (num("TEXT1X")? as f64, num("TEXT1Y")? as f64);
    let pos = if manual {
        t1
    } else {
        let r = rotation.to_radians();
        let up = (-r.sin(), r.cos());
        let shift = if inside { 0.5 } else { -1.0 } * DIM_TEXT_BOX_DELTA * height as f64;
        (t1.0 + shift * up.0, t1.1 + shift * up.1)
    };
    let tt = p
        .get("USETTFONTS")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"));
    let font = if tt {
        Font::TrueType {
            name: p.get("FONTNAME").unwrap_or("Arial").trim().to_string(),
            bold: p.get("BOLD").is_some_and(|v| v.trim() == "TRUE"),
            italic: p.get("ITALIC").is_some_and(|v| v.trim() == "TRUE"),
        }
    } else {
        Font::Stroke
    };
    Some(tr_model::DimText {
        text,
        position: Point::new(pos.0.round() as Coord, pos.1.round() as Coord),
        height,
        stroke_width: num("TEXTLINEWIDTH").unwrap_or(0),
        rotation,
        font,
    })
}

/// `p` lies on the segment a–b (within 0.05 mil = 127 000 units).
fn on_segment(a: Point, b: Point, p: Point) -> bool {
    let (ax, ay, bx, by, px, py) = (
        a.x as f64, a.y as f64, b.x as f64, b.y as f64, p.x as f64, p.y as f64,
    );
    let len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
    if len == 0.0 {
        return false;
    }
    let cross = ((bx - ax) * (py - ay) - (by - ay) * (px - ax)).abs() / len;
    let tol = 127_000.0;
    cross < tol
        && px >= ax.min(bx) - tol
        && px <= ax.max(bx) + tol
        && py >= ay.min(by) - tol
        && py <= ay.max(by) + tol
}

pub fn read_pcbdoc(path: &std::path::Path) -> crate::Result<(Board, PcbReadStats)> {
    let bytes = std::fs::read(path)?;
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    read_pcbdoc_bytes(&name, &bytes)
}

/// Raw (still compressed) data of an embedded model stream (`EmbeddedModel::stream`). RefEDA stores STEP text
/// zlib-compressed; decompression is left to the caller (tr-3d) so this crate needs no inflate dependency.
pub fn read_embedded_model_raw(
    path: &std::path::Path,
    stream_index: u32,
) -> crate::Result<Vec<u8>> {
    let bytes = std::fs::read(path)?;
    let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(&bytes[..]))
        .map_err(|e| crate::Error::Format(format!("not a compound file: {e}")))?;
    stream(&mut comp, &format!("/Models/{stream_index}"))
        .ok_or_else(|| crate::Error::Format(format!("no model stream {stream_index}")))
}

/// Simple scope forms → model scopes; everything else stays a raw query (since tr-model 0.23.0 the code lives in
/// [`tr_model::rule_record::parse_scope`]).
pub fn parse_scope(q: &str, stack: &Stackup) -> tr_model::rules::Scope {
    tr_model::rule_record::parse_scope(q, stack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::parse_props;

    /// QUEUE Q-099: the keys of a `Polygons6` record behind the three Pour Over states, Obey Rules and the hatch
    /// modes. POUROVERSTYLE 0 / 1 / 2 is measured; the spellings Horizontal / Vertical are UNVERIFIED (never seen).
    #[test]
    fn pour_settings_pour_over_obey_rules_hatch_modes() {
        use tr_model::{HatchMode, PourOver};
        let st = |t: &str| pour_settings(&parse_props(t.as_bytes()));
        // the three measured pairs (0 below)
        assert_eq!(
            st("|POUROVER=TRUE|POUROVERSTYLE=1").pour_over(),
            PourOver::AllSameNetObjects
        );
        assert_eq!(
            st("|POUROVER=FALSE|POUROVERSTYLE=2").pour_over(),
            PourOver::SameNetPolygonsOnly
        );
        assert_eq!(
            st("|POUROVER=FALSE").pour_over(),
            PourOver::SameNetPolygonsOnly
        );
        assert_eq!(
            st("|POUROVER=FALSE|POUROVERSTYLE=0").pour_over(),
            PourOver::Nothing
        );
        // Obey Rules: the key is TRUE or absent
        let s = st("|REMOVENECKS=TRUE|NECKWIDTHTHRESHOLD=5mil|NECKWIDTHFROMRULE=TRUE");
        assert!(s.neck_from_rule);
        assert_eq!(s.min_neck, tr_model::units::mil(5.0));
        assert!(!st("|REMOVENECKS=TRUE|NECKWIDTHTHRESHOLD=5mil").neck_from_rule);
        for (text, mode) in [
            ("Solid", None),
            ("None", None),
            ("45Degree", Some(HatchMode::Deg45)),
            ("90Degree", Some(HatchMode::Deg90)),
            ("Horizontal", Some(HatchMode::Horizontal)),
            ("VERTICAL", Some(HatchMode::Vertical)),
        ] {
            let s = st(&format!(
                "|HATCHSTYLE={text}|TRACKWIDTH=10mil|GRIDSIZE=40mil"
            ));
            assert_eq!(s.fill.hatch_mode(), mode, "{text}");
        }
    }

    // the record → kind code moved to tr-model `rule_record` (0.23.0); these tests keep pinning it through the reader's
    // record parser
    fn clearance_objects(p: &tr_model::sch::Props) -> Option<tr_model::RuleKind> {
        tr_model::rule_record::extras_of(&p.0)
            .into_iter()
            .find(|k| matches!(k, tr_model::RuleKind::ClearanceObjects { .. }))
    }
    fn plane_connect_full(p: &tr_model::sch::Props) -> Option<tr_model::RuleKind> {
        tr_model::rule_record::extras_of(&p.0)
            .into_iter()
            .find(|k| matches!(k, tr_model::RuleKind::PlaneConnectFull { .. }))
    }

    #[test]
    fn mechanical_kinds_from_both_tables() {
        // keys as the corpus boards write them (values synthetic)
        let r = parse_props(
            b"|LAYER68NAME=Top Courtyard|LAYER68MECHENABLED=TRUE|LAYER68MECHKIND=CourtyardTop|LAYER57MECHKIND=\
              |V9_CACHE_LAYER90_LAYERID=16908309|V9_CACHE_LAYER90_MECHKIND=CourtyardBottom\
              |V9_CACHE_LAYER80_LAYERID=16908300|V9_CACHE_LAYER80_MECHKIND=Other\
              |V9_CACHE_LAYER3_LAYERID=16842753|V9_CACHE_LAYER3_MECHKIND=Nonsense",
        );
        let k = mechanical_kinds(&r);
        assert_eq!(k.get(&12).map(String::as_str), Some("CourtyardTop"));
        assert_eq!(k.get(&21).map(String::as_str), Some("CourtyardBottom"));
        // the 1–16 key wins over the V9 table for the same layer
        assert_eq!(k.get(&12).map(String::as_str), Some("CourtyardTop"));
        assert!(!k.contains_key(&1), "empty kind left out");
        assert_eq!(
            k.len(),
            2,
            "a copper layer id is not a mechanical layer: {k:?}"
        );
        let mut st = tr_model::Stackup::simple(2, 1_600_000);
        st.mechanical_kinds = k;
        assert_eq!(st.courtyard_layer(tr_model::Side::Top), Some(12));
        assert_eq!(st.courtyard_layer(tr_model::Side::Bottom), Some(21));
    }

    #[test]
    fn mechanical_layers_pairs_and_beyond_16() {
        // keys as written by the PcbDoc Board6 record (values synthetic)
        let r = parse_props(
            b"|LAYER59NAME=Top Courtyard|LAYER59MECHENABLED=TRUE|LAYER60NAME=Bottom Courtyard|LAYER60MECHENABLED=FALSE\
              |LAYER57NAME=Mechanical 1|LAYER57MECHENABLED=FALSE|MECHPAIR0L1=MECHANICAL3|MECHPAIR0L2=MECHANICAL4\
              |MECHPAIR1L1=MECHANICAL17|MECHPAIR1L2=MECHANICAL18\
              |V9_CACHE_LAYER70_LAYERID=16908305|V9_CACHE_LAYER70_NAME=Top Component Center|V9_CACHE_LAYER70_MECHENABLED=TRUE\
              |V9_CACHE_LAYER71_LAYERID=16908306|V9_CACHE_LAYER71_NAME=Bottom Component Center\
              |V9_CACHE_LAYER72_LAYERID=16908308|V9_CACHE_LAYER72_NAME=Mechanical 20|V9_CACHE_LAYER72_MECHENABLED=TRUE",
        );
        let (en, pairs, names) = mechanical_layers(&r);
        assert_eq!(
            en,
            vec![
                (3, "Top Courtyard".to_string()),
                (17, "Top Component Center".to_string()),
                (20, "Mechanical 20".to_string())
            ]
        );
        assert_eq!(pairs, vec![(3, 4), (17, 18)]);
        assert_eq!(names.get(&4).map(String::as_str), Some("Bottom Courtyard"));
        assert_eq!(
            names.get(&18).map(String::as_str),
            Some("Bottom Component Center")
        );
        assert_eq!(names.get(&1).map(String::as_str), Some("Mechanical 1"));
    }

    #[test]
    fn clearance_object_table_from_a_record() {
        // keys as in the corpus clearance rules (values synthetic)
        let r = parse_props(b"|RULEKIND=Clearance|NAME=Clearance|GAP=5.9055mil|OBJECTCLEARANCES=ClearanceObj_Poly-ClearanceObj_Hole:98425;ClearanceObj_Track-ClearanceObj_Hole:50000;bogus");
        let Some(tr_model::RuleKind::ClearanceObjects { pairs }) = clearance_objects(&r) else {
            panic!("no table")
        };
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "Poly");
        assert_eq!(pairs[0].1, "Hole");
        assert_eq!(pairs[0].2, tr_model::units::mil(9.8425));
        assert_eq!(pairs[1].2, tr_model::units::mil(5.0));
        let plain = parse_props(b"|RULEKIND=Clearance|GAP=5mil");
        assert!(clearance_objects(&plain).is_none());
        assert_eq!(
            tr_model::RuleKind::ClearanceObjects { pairs: vec![] }.name(),
            "ClearanceObjects",
            "never answers a plain Clearance query"
        );
    }

    #[test]
    fn plane_connect_full_and_pullback_from_records() {
        // rule record with the keys seen in the corpus files (values synthetic)
        let r = parse_props(b"|RULEKIND=PlaneConnect|NAME=PlaneConnect|PAD.PLANECONNECTSTYLE=Relief|PAD.RELIEFEXPANSION=19.685mil|PAD.RELIEFENTRIES=4|PAD.RELIEFCONDUCTORWIDTH=11.811mil|PAD.RELIEFAIRGAP=9.8425mil|VIA.PLANECONNECTSTYLE=Direct|VIA.RELIEFEXPANSION=10mil");
        match plane_connect_full(&r) {
            Some(tr_model::RuleKind::PlaneConnectFull {
                pad,
                via,
                pad_expansion,
                via_expansion,
                relief_angle,
            }) => {
                assert_eq!(
                    pad,
                    tr_model::ConnectStyle::Relief {
                        conductor_width: length("11.811mil"),
                        entries: 4,
                        air_gap: length("9.8425mil")
                    }
                );
                assert_eq!(via, tr_model::ConnectStyle::Direct);
                assert_eq!(pad_expansion, length("19.685mil"));
                assert_eq!(via_expansion, length("10mil"));
                assert_eq!(relief_angle, None);
            }
            other => panic!("{other:?}"),
        }
        assert!(plane_connect_full(&parse_props(b"|RULEKIND=Clearance|GAP=10mil")).is_none());
        // 4-layer board: Top -> Internal Plane 1 (id 39) -> Mid 1 (id 2) -> Bottom
        let b = parse_props(b"|LAYER1NEXT=39|LAYER39NEXT=2|LAYER2NEXT=32|LAYER39NAME=GND plane|PLANE1NETNAME=GND|V9_CACHE_LAYER51_LAYERID=16842753|V9_CACHE_LAYER51_PULLBACKDISTANCE=30mil|V9_CACHE_LAYER52_LAYERID=16842754|V9_CACHE_LAYER52_PULLBACKDISTANCE=40mil");
        let (st, map) = stack_from_board(&b);
        assert_eq!(map.get(&39), Some(&1));
        assert_eq!(st.plane_pullback(1), length("30mil"));
        assert_eq!(st.plane_pullback.len(), 1, "plane 2 is not in the stack");
        assert_eq!(st.plane_pullback(2), tr_model::Stackup::DEFAULT_PULLBACK);
    }
}

#[cfg(test)]
mod dimension_text_tests {
    use super::*;

    fn record(extra: &str) -> Props {
        parse_props(
            format!(
                "|LAYER=MECHANICAL13|DIMENSIONKIND=1|ANGLE=0|X1=0mil|Y1=200mil|LINEWIDTH=10mil|TEXTHEIGHT=60mil\
                 |TEXTLINEWIDTH=6mil|TEXTGAP=10mil|TEXTPREFIX=\
                 |ARROWSIZE=40mil|ARROWLENGTH=100mil|EXTENSIONOFFSET=10mil|EXTENSIONPICKGAP=10mil\
                 |REFERENCE0POINTX=0mil|REFERENCE0POINTY=0mil|REFERENCE0OBJECTSTRING=Point|TEXT1ANGLE=0\
                 |FONTNAME=Consolas{extra}"
            )
            .as_bytes(),
        )
    }

    fn text(extra: &str) -> tr_model::DimText {
        let board = BoardBuilder::new(2, mil(62.0)).build();
        dimension_lines(&record(extra), &HashMap::new(), &board)
            .expect("linear dimension")
            .text
            .expect("dimension text")
    }

    const MM: &str = "|TEXTDIMENSIONUNIT=Millimeters|TEXTPRECISION=2|TEXTSUFFIX=mm|USETTFONTS=TRUE";

    #[test]
    fn auto_text_between_the_arrows_moves_half_the_box_delta_up() {
        let t = text(&format!("|TEXTPOSITION=Auto|REFERENCE1POINTX=1000mil|REFERENCE1POINTY=0mil|TEXT1X=400mil|TEXT1Y=180mil{MM}"));
        assert_eq!(t.text, "25.40mm");
        assert_eq!(t.position.x, mil(400.0));
        let dy = t.position.y - mil(180.0);
        assert!(
            (dy - mil(0.5 * DIM_TEXT_BOX_DELTA * 60.0)).abs() <= 1,
            "{dy}"
        );
        assert_eq!(t.height, mil(60.0));
        assert_eq!(t.rotation, 0.0);
        assert!(matches!(t.font, Font::TrueType { ref name, .. } if name == "Consolas"));
    }

    #[test]
    fn auto_text_outside_moves_a_full_box_delta_down() {
        // 40 mil span: the text box does not fit between the arrows
        let t = text(&format!("|TEXTPOSITION=Auto|REFERENCE1POINTX=40mil|REFERENCE1POINTY=0mil|TEXT1X=-100mil|TEXT1Y=230mil{MM}"));
        assert_eq!(t.text, "1.02mm");
        let dy = t.position.y - mil(230.0);
        assert!((dy + mil(DIM_TEXT_BOX_DELTA * 60.0)).abs() <= 1, "{dy}");
    }

    #[test]
    fn manual_text_keeps_the_stored_location() {
        let t = text("|TEXTPOSITION=Manual|REFERENCE1POINTX=1000mil|REFERENCE1POINTY=0mil|TEXT1X=123mil|TEXT1Y=456mil\
                      |TEXTDIMENSIONUNIT=Mils|TEXTPRECISION=1|TEXTSUFFIX=|USETTFONTS=FALSE");
        assert_eq!(t.text, "1000.0");
        assert_eq!(t.position, Point::new(mil(123.0), mil(456.0)));
        assert_eq!(t.font, Font::Stroke);
        assert_eq!(t.stroke_width, mil(6.0));
    }

    #[test]
    fn value_rounds_in_two_decimal_steps() {
        assert_eq!(dim_value_string(2.004_999_6, 2), "2.01");
        assert_eq!(dim_value_string(3.25, 4), "3.2500");
        assert_eq!(dim_value_string(0.125, 3), "0.125");
        assert_eq!(dim_value_string(12.0, 0), "12");
        assert_eq!(dim_value_string(-0.001, 2), "0.00");
    }
}

#[cfg(test)]
#[path = "pcbdoc_text_style_tests.rs"]
mod text_style_tests;
