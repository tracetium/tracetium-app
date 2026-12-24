//! Interactive bill of materials: one HTML file with the board seen from both sides and the parts grouped by value and
//! footprint. A click on a line shows its parts on the board and the other way round; the browser remembers which parts
//! are placed. The file needs no network and no other file; its script is our own (`page.js`).
//!
//! Every text of the design is data: it is inside one JSON block that cannot end its `<script>` element, and the script
//! puts it on the page as text only. The content security policy of the page allows exactly our script (by its digest)
//! and no connection.

mod svg;

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tr_model::{Board, ComponentId, HoleKind, Side};
use tr_out::assembly::{bom_lines_with, BomColumn, BomOptions, Variant};
use tr_out::gerber::{LayerImage, Prim};
use tr_out::image::{contour_rverts, hole_geometry, layer_image, OutLayer};
use tr_out::OutFile;

const SCRIPT: &str = include_str!("page.js");
const STYLE: &str = include_str!("page.css");

/// One variant of the project as the ordinary bill of materials gets it.
pub struct BomVariant<'a> {
    pub name: &'a str,
    /// The board with the variant's parameter values. The first components are those of the drawn board in the same
    /// order; parts that exist only in the schematic follow them.
    pub board: &'a Board,
    pub fitted: Variant,
}

/// What the page says about itself.
pub struct PageInfo<'a> {
    pub project: &'a str,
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
    let copper = [
        layer_image(board, OutLayer::Copper(0)),
        layer_image(
            board,
            OutLayer::Copper(board.copper_count().saturating_sub(1)),
        ),
    ];
    let silk = [
        layer_image(board, OutLayer::Silk(Side::Top)),
        layer_image(board, OutLayer::Silk(Side::Bottom)),
    ];
    let (outline, extent) = profile(board);
    let data = json!({
        "project": info.project,
        "board": info.board,
        "program": info.program,
        "first": first.min(variants.len().saturating_sub(1)),
        "outline": outline,
        "extent": extent,
        "free": copper.each_ref().map(|img| free_pads(board, img)),
        "holes": holes(board),
        "silk": silk.each_ref().map(silk_runs),
        "parts": parts(board, &copper),
        "variants": variants.iter().map(|v| variant(v, board.components().len())).collect::<Vec<_>>(),
    });
    let mut skipped: HashMap<&'static str, usize> = HashMap::new();
    for img in &silk {
        for (what, n) in &img.skipped {
            *skipped.entry(*what).or_default() += n;
        }
    }
    let mut skipped: Vec<_> = skipped.into_iter().collect();
    skipped.sort_unstable();
    OutFile {
        name: file_name,
        bytes: html(&data, info).into_bytes(),
        skipped,
    }
}

/// Board outline with its cut-outs, and the box around it (`None`: the board has no outline).
fn profile(board: &Board) -> (String, Option<[f64; 4]>) {
    let p = tr_out::regions::board_profile(board);
    let mut d = String::new();
    let mut extent: Option<[f64; 4]> = None;
    for v in &p.outer {
        // the whole circle of an arc: never too small, and a rounded corner has it inside the board
        let (c, r) = v.arc.map_or((v.p, 0.0), |(c, _)| {
            let r = ((v.p.x - c.x) as f64).hypot((v.p.y - c.y) as f64) / 1e6;
            (c, r)
        });
        let (x, y) = (mm(c.x), mm(c.y));
        let e = extent.get_or_insert([x - r, y - r, x + r, y + r]);
        *e = [
            e[0].min(x - r),
            e[1].min(y - r),
            e[2].max(x + r),
            e[3].max(y + r),
        ];
        let (x, y) = (mm(v.p.x), mm(v.p.y));
        *e = [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)];
    }
    svg::contour(&mut d, &p.outer, true);
    for c in &p.cutouts {
        svg::contour(&mut d, c, false);
    }
    (d, extent)
}

/// The pads that belong to no component (fiducials, test points, mounting holes).
fn free_pads(board: &Board, img: &LayerImage) -> String {
    let mut d = String::new();
    for prim in &img.prims {
        if let Prim::Flash {
            ap,
            at,
            pad: Some(pad),
            ..
        } = prim
        {
            if board.pad(*pad).is_some_and(|p| p.component.is_none()) {
                svg::flash(&mut d, img, *ap, *at);
            }
        }
    }
    d
}

/// The holes of all pads.
fn holes(board: &Board) -> String {
    let mut d = String::new();
    for p in board.pads().iter() {
        let Some(h) = &p.hole else { continue };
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
fn parts(board: &Board, copper: &[LayerImage; 2]) -> Vec<Value> {
    let mut pads: [HashMap<ComponentId, String>; 2] = Default::default();
    for (img, pads) in copper.iter().zip(&mut pads) {
        for prim in &img.prims {
            let Prim::Flash {
                ap,
                at,
                pad: Some(pad),
                ..
            } = prim
            else {
                continue;
            };
            if let Some(c) = board.pad(*pad).and_then(|p| p.component) {
                svg::flash(pads.entry(c).or_default(), img, *ap, *at);
            }
        }
    }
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
    let mut index: HashMap<Key, VecDeque<usize>> = HashMap::new();
    for (i, c) in v.board.components().iter().enumerate() {
        if c.kind.in_bom() {
            let key = (
                c.designator.as_str(),
                c.comment.as_str(),
                c.footprint.as_str(),
                v.fitted.fitted(c),
            );
            index.entry(key).or_default().push_back(i);
        }
    }
    let lines: Vec<Value> = bom_lines_with(v.board, &v.fitted, &grouping())
        .iter()
        .map(|l| {
            let parts: Vec<Value> = l
                .designators
                .iter()
                .map(|d| {
                    let key = (d.as_str(), l.value.as_str(), l.footprint.as_str(), l.fitted);
                    let i = index.get_mut(&key).and_then(VecDeque::pop_front);
                    json!([d, i.filter(|i| *i < on_board)])
                })
                .collect();
            let params: Vec<_> = l.params.iter().filter(|(_, v)| !v.is_empty()).collect();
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
