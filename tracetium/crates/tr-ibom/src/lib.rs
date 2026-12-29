//! Interactive bill of materials: one HTML file with the board seen from both sides and the parts grouped by value and
//! footprint. A click on a line shows its parts on the board and the other way round; the browser remembers which parts
//! are placed. The file needs no network and no other file; its script is our own (`page.js`).
//!
//! Every text of the design is data: it is inside one JSON block that cannot end its `<script>` element, and the script
//! puts it on the page as text only. The content security policy of the page allows exactly our script (by its digest)
//! and no connection.

mod svg;

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tr_model::{Board, Component, ComponentId, HoleKind, Layer, PadId, RegionKind, Side};
use tr_out::assembly::{bom_lines_with, BomColumn, BomOptions, Variant};
use tr_out::gerber::LayerImage;
use tr_out::image::{contour_rverts, hole_geometry, layer_image, npth_without_copper, OutLayer};
use tr_out::pads::{pad_geom, PadAp};
use tr_out::OutFile;

const SCRIPT: &str = include_str!("page.js");
const STYLE: &str = include_str!("page.css");

/// One variant of the project as the ordinary bill of materials gets it.
pub struct BomVariant<'a> {
    /// Variant name shown in the page's variant list.
    pub name: &'a str,
    /// The board with the variant's parameter values. The first components are those of the drawn board in the same
    /// order; parts that exist only in the schematic follow them.
    pub board: &'a Board,
    /// The designators this variant does not fit; the page counts and lists only the fitted parts.
    pub fitted: Variant,
}

/// What the page says about itself.
pub struct PageInfo<'a> {
    /// Project name shown in the page title and header.
    pub project: &'a str,
    /// Board document name shown next to the project name.
    pub board: &'a str,
    /// Program name and version.
    pub program: &'a str,
}

/// How the parts are grouped: value and footprint.
pub fn grouping() -> BomOptions {
    BomOptions {
        group_by: Some(vec![BomColumn::Value, BomColumn::Footprint]),
        ..BomOptions::default()
    }
}

fn mm(v: i64) -> f64 {
    // four places are 0.1 µm
    (v as f64 / 1e2).round() / 1e4
}

/// The page of `board`. `first` is the index of the variant shown at first; no variant at all gives an empty list.
pub fn interactive_bom(
    board: &Board,
    variants: &[BomVariant],
    first: usize,
    info: &PageInfo,
    file_name: String,
) -> OutFile {
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let pads = pads(board, &mut skipped);
    let silk = [
        layer_image(board, OutLayer::Silk(Side::Top)),
        layer_image(board, OutLayer::Silk(Side::Bottom)),
    ];
    let (outline, extent) = profile(board, &mut skipped);
    let data = json!({
        "project": info.project,
        "board": info.board,
        "program": info.program,
        "first": first.min(variants.len().saturating_sub(1)),
        "outline": outline,
        "extent": extent,
        "free": &pads.free,
        "holes": holes(board, &mut skipped),
        "silk": silk.each_ref().map(silk_runs),
        "parts": parts(board, pads.of_parts),
        "variants": variants.iter().map(|v| variant(v, board.components().len())).collect::<Vec<_>>(),
    });
    for img in &silk {
        for (what, n) in &img.skipped {
            *skipped.entry(*what).or_default() += n;
        }
    }
    OutFile {
        name: file_name,
        bytes: html(&data, info).into_bytes(),
        skipped: skipped.into_iter().collect(),
    }
}

/// Board outline with its cut-outs, and the box around it (`None`: the board has no outline).
fn profile(
    board: &Board,
    skipped: &mut BTreeMap<&'static str, usize>,
) -> (String, Option<[f64; 4]>) {
    let p = tr_out::regions::board_profile(board);
    for what in p.report {
        *skipped.entry(what).or_default() += 1;
    }
    let mut d = String::new();
    svg::contour(&mut d, &p.outer, true);
    for c in &p.cutouts {
        svg::contour(&mut d, c, false);
    }
    (d, svg::extent(&p.outer))
}

/// The copper of the pads on the top and on the bottom side.
#[derive(Default)]
struct Pads {
    of_parts: [HashMap<ComponentId, String>; 2],
    /// Pads that belong to no component (fiducials, test points, mounting holes).
    free: [String; 2],
}

fn pads(board: &Board, skipped: &mut BTreeMap<&'static str, usize>) -> Pads {
    let n = board.copper_count();
    let outer = [0, n.saturating_sub(1)];
    // the copper areas that make up a pad of a shape of its own
    let mut areas: HashMap<(PadId, usize), Vec<&tr_model::Region>> = HashMap::new();
    for r in board.regions().iter() {
        let drawn = r.kind == RegionKind::Copper && !r.flags.keepout;
        if let (Some(pad), true) = (r.pad, drawn) {
            for (side, layer) in outer.into_iter().enumerate() {
                if r.layer == Layer::Copper(layer) {
                    areas.entry((pad, side)).or_default().push(r);
                }
            }
        }
    }
    let mut all = Pads::default();
    for p in board.pads().iter() {
        if !p.rotation.is_finite() {
            // damaged file data: drawn without its turn the pad would look valid in a wrong place
            *skipped.entry(BAD_ROTATION).or_default() += 1;
            continue;
        }
        for (side, layer) in outer.into_iter().enumerate() {
            let Some(shape) = p.shape_on(layer, n) else {
                continue;
            };
            if npth_without_copper(p, shape) {
                continue;
            }
            let d = match p.component {
                Some(c) => all.of_parts[side].entry(c).or_default(),
                None => &mut all.free[side],
            };
            let before = d.len();
            let g = pad_geom(shape, p.rotation, 0);
            let at = tr_out::geom::pt(p.position) + g.offset;
            if !g.ap.is_empty() {
                match &g.ap {
                    PadAp::Std(shape) => svg::standard(d, *shape, at),
                    PadAp::Outline(contours) => svg::outline(d, contours, at),
                }
            }
            for r in areas.get(&(p.id, side)).into_iter().flatten() {
                svg::contour(d, &contour_rverts(&r.shape.outer), true);
                for hole in &r.shape.holes {
                    svg::contour(d, &contour_rverts(hole), false);
                }
            }
            if d.len() == before {
                *skipped
                    .entry("pad with an empty or zero-size shape")
                    .or_default() += 1;
            }
        }
    }
    all
}

/// Report line of a pad whose rotation is not a finite number; neither its copper nor its hole is drawn.
const BAD_ROTATION: &str = "pad with a rotation that is not a finite number";
/// Report line of a hole whose diameter is zero or negative; the hole is not drawn.
const BAD_HOLE: &str = "pad hole with a zero or negative diameter";

/// The holes of all pads. A pad with a damaged rotation is reported by [`pads`] already and its hole is left out
/// silently here; a hole without a positive diameter is left out and reported.
fn holes(board: &Board, skipped: &mut BTreeMap<&'static str, usize>) -> String {
    let mut d = String::new();
    for p in board.pads().iter() {
        let Some(h) = &p.hole else { continue };
        if !p.rotation.is_finite() {
            continue;
        }
        if h.diameter <= 0 {
            *skipped.entry(BAD_HOLE).or_default() += 1;
            continue;
        }
        let at = |q: tr_out::geom::Pt| (mm(q.x), mm(q.y));
        let (c, ends) = hole_geometry(p, h);
        let (a, b) = ends.unwrap_or((c, c));
        let square = matches!(h.kind, HoleKind::Square);
        let size = mm(tr_out::geom::nm(h.diameter));
        if square {
            // drawn as its round tool: the picture needs the place, not the shape
            svg::bar(&mut d, at(c), at(c), size);
        } else {
            svg::bar(&mut d, at(a), at(b), size);
        }
    }
    d
}

fn silk_runs(img: &LayerImage) -> Vec<Value> {
    svg::runs(img)
        .into_iter()
        .map(|r| {
            let lines: Vec<Value> = r
                .strokes
                .iter()
                .map(|(w, d)| json!([*w as f64 / 1e4, d]))
                .collect();
            json!({ "dark": r.dark, "fill": r.fill, "lines": lines })
        })
        .collect()
}

/// The components of the board in their order: name, side, place, outline and pads on both sides.
fn parts(board: &Board, mut pads: [HashMap<ComponentId, String>; 2]) -> Vec<Value> {
    let mut boxes: HashMap<ComponentId, tr_model::Rect> = HashMap::new();
    let mut grow = |c: ComponentId, r: tr_model::Rect| {
        boxes.entry(c).and_modify(|b| *b = b.union(r)).or_insert(r);
    };
    for p in board.pads().iter() {
        if let Some(c) = p.component {
            grow(c, p.bbox());
        }
    }
    let mut outlines: HashMap<ComponentId, String> = HashMap::new();
    for side in [Side::Top, Side::Bottom] {
        for (c, o) in tr_out::pdf::component_outlines(board, side) {
            grow(c, o.bbox());
            let d = outlines.entry(c).or_default();
            svg::contour(d, &contour_rverts(&o), true);
        }
    }
    let side = |c: Side| usize::from(c == Side::Bottom);
    board
        .components()
        .iter()
        .map(|c| {
            let at = tr_out::geom::pt(c.position);
            // a part without pads and outline still has a place to click
            let (x, y) = (mm(at.x), mm(at.y));
            let r = boxes.get(&c.id).filter(|r| !r.is_empty());
            let frame = r.map_or([x - 0.5, y - 0.5, x + 0.5, y + 0.5], |r| {
                let (a, b) = (tr_out::geom::pt(r.min), tr_out::geom::pt(r.max));
                [mm(a.x), mm(a.y), mm(b.x), mm(b.y)]
            });
            let [x0, y0, x1, y1] = frame;
            let outline = outlines
                .remove(&c.id)
                .unwrap_or_else(|| format!("M{x0} {y0}L{x1} {y0}L{x1} {y1}L{x0} {y1}Z"));
            json!({
                "name": c.designator,
                "side": side(c.side),
                "box": frame,
                "outline": outline,
                "pads": pads.each_mut().map(|m| m.remove(&c.id).unwrap_or_default()),
            })
        })
        .collect()
}

/// The lines of a variant. Each part is its name and the index of its component on the board (`null`: only in the
/// schematic); two components with one name are told apart by their order.
fn variant(v: &BomVariant, on_board: usize) -> Value {
    type Key<'a> = (&'a str, &'a str, &'a str, bool);
    let mut index: HashMap<Key, VecDeque<(usize, &Component)>> = HashMap::new();
    for (i, c) in v.board.components().iter().enumerate() {
        if c.kind.in_bom() {
            let key = (
                c.designator.as_str(),
                c.comment.as_str(),
                c.footprint.as_str(),
                v.fitted.fitted(c),
            );
            index.entry(key).or_default().push_back((i, c));
        }
    }
    let lines: Vec<Value> = bom_lines_with(v.board, &v.fitted, &grouping())
        .iter()
        .map(|l| {
            let mut parts = Vec::new();
            let mut components = Vec::new();
            for d in &l.designators {
                let key = (d.as_str(), l.value.as_str(), l.footprint.as_str(), l.fitted);
                let found = index.get_mut(&key).and_then(VecDeque::pop_front);
                components.extend(found.map(|(_, c)| c));
                let i = found.map(|(i, _)| i).filter(|i| *i < on_board);
                parts.push(json!([d, i]));
            }
            let params: Vec<Value> = l
                .params
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(name, _)| json!([name, values(name, &components)]))
                .collect();
            json!({
                "value": l.value,
                "footprint": l.footprint,
                "fitted": l.fitted,
                "params": params,
                "parts": parts,
            })
        })
        .collect();
    json!({ "name": v.name, "lines": lines })
}

/// The values of a parameter among the parts of a line, each with the names of its parts – without them when all parts
/// have the same.
fn values(name: &str, parts: &[&Component]) -> Vec<Value> {
    let mut by_value: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for c in parts {
        let value = c.parameters.get(name).map_or("", String::as_str);
        by_value.entry(value).or_default().push(&c.designator);
    }
    let one = by_value.len() == 1;
    by_value
        .into_iter()
        .map(|(value, names)| {
            if one {
                json!([value])
            } else {
                json!([value, names])
            }
        })
        .collect()
}

/// Text for HTML content.
fn esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c if c.is_control() => " ".into(),
            c => c.to_string(),
        })
        .collect()
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let v = (u32::from(c[0]) << 16)
            | (u32::from(c.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(c.get(2).copied().unwrap_or(0));
        for k in 0..4 {
            if k <= c.len() {
                out.push(char::from(ABC[(v >> (18 - 6 * k) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn html(data: &Value, info: &PageInfo) -> String {
    // the browser reads line ends as \n before it takes the digest of the script
    let script = SCRIPT.replace("\r\n", "\n");
    let digest = base64(&Sha256::digest(script.as_bytes()));
    // `<` is the one character that could end the block or open a comment in it
    let data = data.to_string().replace('<', "\\u003c");
    let title = esc(&format!("{} – interactive bill of materials", info.board));
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; \
         script-src 'sha256-{digest}'; base-uri 'none'; form-action 'none'\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>{STYLE}</style></head>\n<body>\n\
         <noscript>This page needs JavaScript. It loads nothing from the network.</noscript>\n\
         <script type=\"application/json\" id=\"data\">{data}</script>\n<script>{script}</script>\n</body></html>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads_the_last_group() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn the_script_never_writes_markup_and_never_connects() {
        for word in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
            "fetch(",
            "XMLHttpRequest",
            "http:",
            "https:",
            "</script",
        ] {
            assert!(!SCRIPT.contains(word), "{word}");
        }
    }
}
