//! IPC-2581 revision C writer (DESIGN §4).
//!
//! One XML document: `Content` (layer/step/BOM refs + dictionaries), `LogisticHeader`, `HistoryRecord`, `Bom`,
//! `Ecad` (`CadHeader`, `CadData` with `Layer`s, `Stackup`, one `Step` holding `Datum`, `Profile`, `Package`s,
//! `Component`s, `LogicalNet`s and one `LayerFeature` per layer).
//!
//! Geometry comes from the same layer images as the Gerber files ([`crate::image::layer_image`]) and the same
//! drill sets as the Excellon files, so all fabrication outputs agree object for object. Units MILLIMETER, numbers
//! written exactly from integer nm. Standard primitives are unrotated dictionary entries; rotation goes into
//! `Xform rotation` (degrees, CCW). Solder-mask layer features are the mask **openings** (same as the Gerber
//! mask file). Element and enumeration names follow the published rev C structure; validation against the official
//! XSD runs in the tests when `TR_OUT_IPC2581_XSD` points at a local copy (the schema is not redistributed here).

use std::collections::{BTreeMap, HashMap};

use tr_model::{Board, Component, DielectricKind, Layer, NetId, Side, StackEntry};

use crate::assembly::{bom_lines, natural_cmp, Variant};
use crate::excellon::{drill_sets, DrillFunc, Hit};
use crate::fmt::{push_i64, push_mm};
use crate::geom::{mdeg, nm, pt, Nm, Pt};
use crate::gerber::{ApFunc, ApShape, LayerImage, Prim, RVert};
use crate::image::OutLayer;
use crate::pads::{pad_geom, PadAp};
use crate::OutFile;

pub const NAMESPACE: &str = "http://webstds.ipc.org/2581";

/// Options for the IPC-2581 document.
#[derive(Clone, Debug)]
pub struct Ipc2581Options {
    /// `FunctionMode mode` (rev C: e.g. `FABRICATION`, `ASSEMBLY`, `FULL`).
    pub mode: &'static str,
    pub software_version: String,
    /// ISO 8601 date-time for `HistoryRecord`; `None` writes a fixed epoch (deterministic tests).
    pub creation_date: Option<String>,
    pub enterprise: String,
    /// Library footprints (run 12, [`crate::footprint`]): package outline fallback and `Package height`.
    pub footprints: Option<std::sync::Arc<crate::footprint::FootprintLib>>,
    /// Clip the silkscreen layers at the solder-mask openings like the Gerber set does with
    /// [`crate::FabOptions::silk_clip`] (run 23); `None` = silk as drawn.
    pub silk_clip: Option<crate::silk_clip::ClipOptions>,
}

impl Default for Ipc2581Options {
    fn default() -> Self {
        Ipc2581Options {
            mode: "FULL",
            software_version: env!("CARGO_PKG_VERSION").into(),
            creation_date: None,
            enterprise: "UNKNOWN".into(),
            footprints: None,
            silk_clip: None,
        }
    }
}

/// Dictionary entry of a standard primitive (unrotated).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StdEntry {
    Circle(Nm),
    RectCenter(Nm, Nm),
    Oval(Nm, Nm),
    RectRound(Nm, Nm, Nm),
    /// First contour = outline, the rest = cut-outs (relative to the placement point, already rotated).
    Contour(Vec<Vec<Pt>>),
    /// Round donut (outer, inner diameter).
    Donut(Nm, Nm),
}

/// Aperture → (dictionary entry, rotation in millidegrees).
pub fn std_entry(s: ApShape, outlines: &[Vec<Vec<Pt>>]) -> (StdEntry, i32) {
    match s {
        ApShape::Circle(d) => (StdEntry::Circle(d), 0),
        ApShape::Rect(w, h) => (StdEntry::RectCenter(w, h), 0),
        ApShape::Obround(w, h) => (StdEntry::Oval(w, h), 0),
        ApShape::RoundRect { w, h, r, rot } => (StdEntry::RectRound(w, h, r), rot),
        ApShape::RotRect { w, h, rot } => (StdEntry::RectCenter(w, h), rot),
        ApShape::RotObround { w, h, rot } => (StdEntry::Oval(w, h), rot),
        ApShape::Outline(k) => (StdEntry::Contour(outlines[k as usize].clone()), 0),
        ApShape::Donut { outer, inner } => (StdEntry::Donut(outer, inner), 0),
    }
}

#[derive(Default)]
pub(crate) struct Dict {
    pub std: Vec<StdEntry>,
    map: HashMap<StdEntry, usize>,
    /// Line width (nm) → index.
    lines: BTreeMap<Nm, usize>,
}

impl Dict {
    pub fn std_id(&mut self, e: StdEntry) -> usize {
        let n = self.std.len();
        *self.map.entry(e).or_insert_with_key(|e| {
            self.std.push(e.clone());
            n
        })
    }
    fn line_id(&mut self, w: Nm) -> usize {
        let n = self.lines.len();
        *self.lines.entry(w).or_insert(n)
    }
}

// ---------------------------------------------------------------- XML helpers

fn esc(out: &mut Vec<u8>, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.extend_from_slice(b"&amp;"),
            '<' => out.extend_from_slice(b"&lt;"),
            '>' => out.extend_from_slice(b"&gt;"),
            '"' => out.extend_from_slice(b"&quot;"),
            '\'' => out.extend_from_slice(b"&apos;"),
            // XML 1.0 forbids most C0 controls; tab / LF / CR become character references.
            '\t' | '\n' | '\r' => {
                out.extend_from_slice(b"&#");
                push_i64(out, c as i64);
                out.push(b';');
            }
            c if (c as u32) < 0x20 => out.push(b' '),
            c => {
                let mut b = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
        }
    }
}

fn a_str(out: &mut Vec<u8>, name: &str, v: &str) {
    out.push(b' ');
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"=\"");
    esc(out, v);
    out.push(b'"');
}

fn a_mm(out: &mut Vec<u8>, name: &str, v: Nm) {
    out.push(b' ');
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"=\"");
    push_mm(out, v);
    out.push(b'"');
}

fn a_int(out: &mut Vec<u8>, name: &str, v: i64) {
    out.push(b' ');
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"=\"");
    push_i64(out, v);
    out.push(b'"');
}

/// Millidegrees as decimal degrees (exact).
fn a_deg(out: &mut Vec<u8>, name: &str, mdeg: i32) {
    out.push(b' ');
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"=\"");
    // push_mm formats a value /1e6; scale millidegrees by 1000 to reuse it.
    push_mm(out, mdeg as i64 * 1000);
    out.push(b'"');
}

fn indent(out: &mut Vec<u8>, n: usize) {
    out.push(b'\n');
    for _ in 0..n {
        out.push(b' ');
    }
}

fn open(out: &mut Vec<u8>, ind: usize, tag: &str) {
    indent(out, ind);
    out.push(b'<');
    out.extend_from_slice(tag.as_bytes());
}

fn close(out: &mut Vec<u8>, ind: usize, tag: &str) {
    indent(out, ind);
    out.extend_from_slice(b"</");
    out.extend_from_slice(tag.as_bytes());
    out.push(b'>');
}

fn location(out: &mut Vec<u8>, ind: usize, p: Pt) {
    open(out, ind, "Location");
    a_mm(out, "x", p.x);
    a_mm(out, "y", p.y);
    out.extend_from_slice(b"/>");
}

fn xform_rot(out: &mut Vec<u8>, ind: usize, rot: i32, mirror: bool) {
    if rot == 0 && !mirror {
        return;
    }
    open(out, ind, "Xform");
    if rot != 0 {
        a_deg(out, "rotation", rot);
    }
    if mirror {
        a_str(out, "mirror", "true");
    }
    out.extend_from_slice(b"/>");
}

/// Closed polygon (`PolyBegin`, steps, back to the start) from region vertices.
fn polygon(out: &mut Vec<u8>, ind: usize, tag: &str, v: &[RVert]) {
    open(out, ind, tag);
    out.push(b'>');
    if let Some(first) = v.first() {
        open(out, ind + 1, "PolyBegin");
        a_mm(out, "x", first.p.x);
        a_mm(out, "y", first.p.y);
        out.extend_from_slice(b"/>");
        for i in 0..v.len() {
            let to = v[(i + 1) % v.len()].p;
            match v[i].arc {
                None => {
                    open(out, ind + 1, "PolyStepSegment");
                    a_mm(out, "x", to.x);
                    a_mm(out, "y", to.y);
                }
                Some((c, ccw)) => {
                    open(out, ind + 1, "PolyStepCurve");
                    a_mm(out, "x", to.x);
                    a_mm(out, "y", to.y);
                    a_mm(out, "centerX", c.x);
                    a_mm(out, "centerY", c.y);
                    a_str(out, "clockwise", if ccw { "false" } else { "true" });
                }
            }
            out.extend_from_slice(b"/>");
        }
    }
    close(out, ind, tag);
}

fn pts_rverts(v: &[Pt]) -> Vec<RVert> {
    v.iter().copied().map(RVert::line).collect()
}

// ---------------------------------------------------------------- layers

/// One IPC-2581 layer.
#[derive(Clone, Debug)]
pub struct IpcLayer {
    pub name: String,
    pub function: &'static str,
    pub side: &'static str,
    pub source: LayerSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerSource {
    Image(OutLayer),
    /// Drill guide of a copper pair (1-based first / last copper, like [`crate::excellon::Span::layers`]): carries the `Span` and
    /// every hole / slot of the drill sets with that pair (plating via `platingStatus`), like RefEDA's export.
    DrillPair(u8, u8),
    /// Stack-up only (dielectric).
    Dielectric,
    /// Listed (keep-out, mechanical, drill drawing / guide) but not filled with features.
    Document,
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::Top => "TOP",
        Side::Bottom => "BOTTOM",
    }
}

/// Fallback copper layer name (`TOP`, `L2` … `L<n-1>`, `BOTTOM`) when the stack-up has no name for the layer.
pub fn copper_name(i: u8, n: u8) -> String {
    if i == 0 {
        "TOP".into()
    } else if i + 1 == n {
        "BOTTOM".into()
    } else {
        format!("L{}", i + 1)
    }
}

/// Document name of copper layer `i`: the board's stack-up name (RefEDA's IPC-2581 export uses the board's own layer
/// names), [`copper_name`] when the model has none.
pub fn ipc_copper_name(board: &Board, i: u8) -> String {
    match board.stackup().copper(i) {
        Some(StackEntry::Copper { name, .. }) if !name.trim().is_empty() => name.clone(),
        _ => copper_name(i, board.copper_count()),
    }
}

/// Stack-up dielectrics that become document layers (mask / overlay thickness entries are covered by the
/// SOLDERMASK / LEGEND layers), with their names (board name, else `Dielectric <k>`).
fn dielectric_layers(board: &Board) -> Vec<(usize, String, &'static str)> {
    let mut v = Vec::new();
    let mut k = 0;
    for (pos, e) in board.stackup().entries.iter().enumerate() {
        if let StackEntry::Dielectric { name, kind, .. } = e {
            let function = match kind {
                DielectricKind::SolderMask | DielectricKind::Overlay => continue,
                // RefEDA writes DIELCORE for every dielectric, prepregs included (3 boards, real data).
                DielectricKind::Core | DielectricKind::Prepreg | DielectricKind::Other => {
                    "DIELCORE"
                }
            };
            k += 1;
            let name = if name.trim().is_empty() {
                format!("Dielectric {k}")
            } else {
                name.clone()
            };
            v.push((pos, name, function));
        }
    }
    v
}

/// Mechanical layers RefEDA's IPC-2581 export lists, by number: the enabled ones, the ones carrying board primitives,
/// and the pair partner of each of those (Top / Bottom Courtyard, … – listed even when not enabled).
fn listed_mechanical(board: &Board) -> Vec<u16> {
    let st = board.stackup();
    let mut set: std::collections::BTreeSet<u16> = st.mechanical.iter().map(|m| m.0).collect();
    let mut used = |l: Layer| {
        if let Layer::Mechanical(k) = l {
            set.insert(k);
        }
    };
    board.tracks().iter().for_each(|o| used(o.layer));
    board.arcs().iter().for_each(|o| used(o.layer));
    board.fills().iter().for_each(|o| used(o.layer));
    board.regions().iter().for_each(|o| used(o.layer));
    board.texts().iter().for_each(|o| used(o.layer));
    for &(a, b) in &st.mechanical_pairs {
        if set.contains(&a) || set.contains(&b) {
            set.insert(a);
            set.insert(b);
        }
    }
    set.into_iter().collect()
}

/// All layers like RefEDA's IPC-2581 export (board layer names): top paste / overlay / solder, copper with the
/// stack-up dielectrics between, bottom solder / overlay / paste, keep-out, the board's mechanical layers, then the
/// drill drawing / drill guide pair layers per copper span (the drill guide carries the holes).
pub fn ipc_layers(board: &Board) -> Vec<IpcLayer> {
    ipc_layers_with(board, &drill_sets(board))
}

fn ipc_layers_with(board: &Board, drills: &[crate::excellon::DrillSet]) -> Vec<IpcLayer> {
    let n = board.copper_count();
    let st = board.stackup();
    let mut v = Vec::new();
    let side_layers = |s: Side, v: &mut Vec<IpcLayer>, outer_first: bool| {
        let sn = side_name(s);
        let mut l = vec![
            IpcLayer {
                name: st.layer_name(Layer::Paste(s)),
                function: "PASTEMASK",
                side: sn,
                source: LayerSource::Image(OutLayer::Paste(s)),
            },
            IpcLayer {
                name: st.layer_name(Layer::Overlay(s)),
                function: "LEGEND",
                side: sn,
                source: LayerSource::Image(OutLayer::Silk(s)),
            },
            IpcLayer {
                name: st.layer_name(Layer::SolderMask(s)),
                function: "SOLDERMASK",
                side: sn,
                source: LayerSource::Image(OutLayer::Mask(s)),
            },
        ];
        if !outer_first {
            l.reverse();
        }
        v.extend(l);
    };
    side_layers(Side::Top, &mut v, true);
    let diels = dielectric_layers(board);
    for (pos, e) in st.entries.iter().enumerate() {
        match e {
            StackEntry::Copper { index, kind, .. } => {
                let i = *index;
                v.push(IpcLayer {
                    name: ipc_copper_name(board, i),
                    function: match kind {
                        tr_model::CopperKind::Plane => "PLANE",
                        tr_model::CopperKind::Signal => "SIGNAL",
                    },
                    side: if i == 0 {
                        "TOP"
                    } else if i + 1 == n {
                        "BOTTOM"
                    } else {
                        "INTERNAL"
                    },
                    source: LayerSource::Image(OutLayer::Copper(i)),
                })
            }
            StackEntry::Dielectric { .. } => {
                if let Some((_, name, function)) = diels.iter().find(|d| d.0 == pos) {
                    v.push(IpcLayer {
                        name: name.clone(),
                        function,
                        side: "NONE",
                        source: LayerSource::Dielectric,
                    })
                }
            }
        }
    }
    side_layers(Side::Bottom, &mut v, false);
    let doc = |name: String, function: &'static str| IpcLayer {
        name,
        function,
        side: "INTERNAL",
        source: LayerSource::Document,
    };
    v.push(doc(st.layer_name(Layer::KeepOut), "DOCUMENT"));
    for k in listed_mechanical(board) {
        v.push(doc(st.layer_name(Layer::Mechanical(k)), "DOCUMENT"));
    }
    // Drill pairs: the through pair, then blind / buried spans in drill-set order.
    if n > 0 {
        let mut pairs: Vec<(u8, u8)> = vec![(1, n)];
        for d in drills {
            let p = d.span.layers(n);
            if !pairs.contains(&p) {
                pairs.push(p);
            }
        }
        for (a, b) in pairs {
            let pair = format!(
                "({} - {})",
                ipc_copper_name(board, a - 1),
                ipc_copper_name(board, b - 1)
            );
            v.push(doc(format!("Drill Drawing {pair}"), "DOCUMENT"));
            v.push(IpcLayer {
                name: format!("Drill Guide {pair}"),
                function: "DRILL",
                side: "INTERNAL",
                source: LayerSource::DrillPair(a, b),
            });
        }
    }
    v
}

// ---------------------------------------------------------------- packages

/// A package pin in the component frame; `std` indexes the dictionary of standard primitives.
#[derive(Clone)]
pub(crate) struct PackagePin {
    pub name: String,
    pub at: Pt,
    pub std: usize,
    pub rot: i32,
    pub thru: bool,
    pub pad: tr_model::PadId,
    /// Absolute pin centre on the board (pad position + rotated shape offset) of this instance.
    pub board_at: Pt,
}

pub(crate) struct Package {
    pub name: String,
    pub pins: Vec<PackagePin>,
    /// Outline in the package frame from the first instance with a 3D body outline (tr-model `ComponentBody`);
    /// `None` → writers fall back to the pin extent box (`Package::pin_box`).
    pub outline: Option<Vec<Pt>>,
    /// Body height (nm): the first instance's `Component::height`, else the library footprint's; 0 = unknown.
    pub height: Nm,
}

/// Extent (w, h) in nm of a dictionary primitive rotated by `rot` millidegrees.
pub(crate) fn entry_extent(e: &StdEntry, rot: i32) -> (f64, f64) {
    let a = (rot as f64 / 1000.0).to_radians();
    let (c, s) = (a.cos().abs(), a.sin().abs());
    let bx = |w: f64, h: f64| (w * c + h * s, w * s + h * c);
    match e {
        StdEntry::Circle(d) | StdEntry::Donut(d, _) => (*d as f64, *d as f64),
        StdEntry::RectCenter(w, h) => bx(*w as f64, *h as f64),
        StdEntry::Oval(w, h) => {
            let m = (*w).min(*h) as f64;
            let (x, y) = bx(*w as f64 - m, *h as f64 - m);
            (x + m, y + m)
        }
        StdEntry::RectRound(w, h, r) => {
            let r = *r as f64;
            let (x, y) = bx(*w as f64 - 2.0 * r, *h as f64 - 2.0 * r);
            (x + 2.0 * r, y + 2.0 * r)
        }
        StdEntry::Contour(cs) => {
            let (mut x0, mut y0, mut x1, mut y1) = (Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN);
            for p in cs.first().into_iter().flatten() {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            if x0 > x1 {
                (0.0, 0.0)
            } else {
                ((x1 - x0) as f64, (y1 - y0) as f64)
            }
        }
    }
}

impl Package {
    /// Pin extent box in the package frame: every pin centre ± half the larger side of its rotated land extent
    /// (contains all copper of axis-aligned and rotated lands; the frozen reference's ODB++ uses the same box for
    /// axis-aligned lands – REPORT run 10). Empty package → the origin.
    pub(crate) fn pin_box(&self, dict: &Dict) -> (Nm, Nm, Nm, Nm) {
        let (mut x0, mut y0, mut x1, mut y1) = (Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN);
        for q in &self.pins {
            let (w, h) = entry_extent(&dict.std[q.std], q.rot);
            let m = (w.max(h) / 2.0).round() as Nm;
            x0 = x0.min(q.at.x - m);
            y0 = y0.min(q.at.y - m);
            x1 = x1.max(q.at.x + m);
            y1 = y1.max(q.at.y + m);
        }
        if x0 > x1 {
            (0, 0, 0, 0)
        } else {
            (x0, y0, x1, y1)
        }
    }
}

/// Body outline of component `c` in its package (= library footprint) frame (inverse placement: translate, rotate back
/// – θ + 180° for a bottom part – and mirror a bottom part back to the top view), counter-clockwise; the first body
/// with ≥ 3 vertices.
pub(crate) fn package_outline(board: &Board, c: &Component) -> Option<Vec<Pt>> {
    let b = board
        .bodies_of(c.id)
        .find(|b| b.outline.vertices.len() >= 3)?;
    let mut v: Vec<Pt> = b
        .outline
        .flatten(crate::pads::ARC_TOL)
        .into_iter()
        .map(|q| {
            if c.side == Side::Bottom {
                // library frame of a bottom part: Rz(θ + 180°) · MirrorX (tr-model 0.13.1)
                let r = pt(crate::geom::rot(q - c.position, -(c.rotation + 180.0)));
                Pt::new(-r.x, r.y)
            } else {
                pt(crate::geom::rot(q - c.position, -c.rotation))
            }
        })
        .collect();
    let a2: i128 = (0..v.len())
        .map(|i| {
            let (p, q) = (v[i], v[(i + 1) % v.len()]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    if a2 < 0 {
        v.reverse();
    }
    Some(v)
}

/// Packages (one per footprint name + pin geometry) and per component: (component, package index, its own pins
/// in package pin order).
pub(crate) type CompPkg<'a> = Vec<(&'a Component, usize, Vec<PackagePin>)>;

/// `by_comment`: RefEDA's IPC-2581 export (oracle R20261103T0407) gives every footprint + Comment value (compared
/// case-insensitively, `10k` = `10K`) a package of its own, numbered in board component order; its ODB++ export
/// (R20261103T2107) splits by geometry only.
pub(crate) fn build_packages<'a>(
    board: &'a Board,
    dict: &mut Dict,
    lib: Option<&crate::footprint::FootprintLib>,
    by_comment: bool,
) -> (Vec<Package>, CompPkg<'a>) {
    let mut packages: Vec<Package> = Vec::new();
    let mut pkg_index: HashMap<(String, PkgKey, String), usize> = HashMap::new();
    let mut comp_pkg: CompPkg = Vec::new();
    for c in board.components().iter() {
        let pins = package_pins(board, c, dict);
        let comment = if by_comment {
            c.comment.to_lowercase()
        } else {
            String::new()
        };
        let key = (c.footprint.clone(), pkg_key(&pins), comment);
        let k = match pkg_index.get(&key) {
            Some(&k) => {
                if packages[k].outline.is_none() {
                    packages[k].outline = package_outline(board, c);
                }
                k
            }
            None => {
                // RefEDA's own exports (ODB++ oracle R20261103T2107, IPC-2581 R20261103T0407): the 2nd, 3rd …
                // geometry of one footprint name is `<footprint>_1`, `<footprint>_2` …
                let same = packages
                    .iter()
                    .filter(|p| {
                        p.name == c.footprint
                            || p.name
                                .strip_prefix(c.footprint.as_str())
                                .and_then(|r| r.strip_prefix('_'))
                                .is_some_and(|n| {
                                    !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                                })
                    })
                    .count();
                let name = if c.footprint.is_empty() {
                    format!("PKG_{}", packages.len() + 1)
                } else if same == 0 {
                    c.footprint.clone()
                } else {
                    format!("{}_{}", c.footprint, same)
                };
                packages.push(Package {
                    name,
                    pins: pins.clone(),
                    outline: package_outline(board, c),
                    height: crate::geom::nm(c.height),
                });
                pkg_index.insert(key, packages.len() - 1);
                packages.len() - 1
            }
        };
        comp_pkg.push((c, k, pins));
    }
    // library fallback: outline when no instance has a body outline, height when no instance has one
    if let Some(lib) = lib {
        for (c, k, _) in &comp_pkg {
            let Some(lp) = lib.get(&c.footprint) else {
                continue;
            };
            let p = &mut packages[*k];
            if p.outline.is_none() {
                p.outline = lp.outline.clone();
            }
            if p.height == 0 {
                p.height = lp.height;
            }
        }
    }
    (packages, comp_pkg)
}

/// Mirror an aperture about the local Y axis (bottom-side component frame).
fn mirror_ap(ap: PadAp) -> PadAp {
    let m = |r: i32| (360_000 - r) % 360_000;
    match ap {
        PadAp::Std(s) => PadAp::Std(match s {
            ApShape::RoundRect { w, h, r, rot } => ApShape::RoundRect {
                w,
                h,
                r,
                rot: m(rot),
            },
            ApShape::RotRect { w, h, rot } => ApShape::RotRect { w, h, rot: m(rot) },
            ApShape::RotObround { w, h, rot } => ApShape::RotObround { w, h, rot: m(rot) },
            s => s,
        }),
        PadAp::Outline(cs) => PadAp::Outline(
            cs.into_iter()
                .map(|c| c.into_iter().rev().map(|p| Pt::new(-p.x, p.y)).collect())
                .collect(),
        ),
    }
}

/// Aperture → (dictionary entry, rotation in millidegrees).
pub(crate) fn pin_entry(ap: PadAp) -> (StdEntry, i32) {
    match ap {
        PadAp::Std(s) => std_entry(s, &[]),
        PadAp::Outline(c) => (StdEntry::Contour(c), 0),
    }
}

/// One pad in a footprint frame given by its origin, rotation and side (bottom → mirrored back to the top view):
/// (pin centre incl. the shape offset, dictionary entry, entry rotation). `None` when the pad has no copper shape.
pub(crate) fn frame_pin(
    p: &tr_model::Pad,
    n: u8,
    origin: tr_model::Point,
    frame_rot: tr_model::units::Angle,
    bottom: bool,
) -> Option<(Pt, StdEntry, i32)> {
    let shape = p
        .shape_on(0, n)
        .or_else(|| p.shape_on(n.saturating_sub(1), n))
        .or_else(|| (0..n).find_map(|i| p.shape_on(i, n)))?;
    let rel = crate::geom::rot(p.position - origin, -frame_rot);
    let g = pad_geom(shape, p.rotation - frame_rot, 0);
    let mut at = pt(rel) + g.offset;
    let mut ap = g.ap;
    if bottom {
        at = Pt::new(-at.x, at.y);
        ap = mirror_ap(ap);
    }
    let (e, rot) = pin_entry(ap);
    Some((at, e, rot))
}

/// `Xform rotation` of a component in millidegrees. IPC-2581 as RefEDA writes and reads it (R20261103T0407, RefEDA
/// export of RefEDA-flipped parts): the package is the library footprint, the transform ROTATES first and then mirrors
/// in X, so a bottom part stored at θ (`T · Rz(θ) · MirrorY`) gets `rotation = 180° − θ`, `mirror = true`
/// (MirrorX · Rz(180° − θ) = Rz(θ) · MirrorY). Top parts: θ.
pub(crate) fn component_xform_mdeg(c: &Component) -> i32 {
    match c.side {
        Side::Top => mdeg(c.rotation),
        Side::Bottom => (180_000 - mdeg(c.rotation)).rem_euclid(360_000),
    }
}

/// [`frame_pin`] in the LIBRARY footprint's frame: tr-model 0.13.1 (RefEDA's own flip) places a bottom part as
/// `T · Rz(θ) · MirrorY` = `T · Rz(θ + 180°) · MirrorX`, so the footprint frame of a bottom part is θ + 180° followed by
/// frame_pin's mirror-X step. IPC-2581 / ODB++ packages use it too since R20261103T0407 (RefEDA's packages are the
/// library footprints; see [`component_xform_mdeg`]).
pub(crate) fn frame_pin_lib(
    p: &tr_model::Pad,
    n: u8,
    origin: tr_model::Point,
    frame_rot: tr_model::units::Angle,
    bottom: bool,
) -> Option<(Pt, StdEntry, i32)> {
    frame_pin(
        p,
        n,
        origin,
        if bottom { frame_rot + 180.0 } else { frame_rot },
        bottom,
    )
}

/// Package pins in the LIBRARY footprint frame (bottom components mirrored back to the top view) – what RefEDA writes
/// (R20261103T0407: its packages equal the library footprint for top and bottom instances).
pub(crate) fn package_pins(board: &Board, c: &Component, dict: &mut Dict) -> Vec<PackagePin> {
    let n = board.copper_count();
    let mut pins = Vec::new();
    for p in board.pads_of(c.id) {
        let Some((at, e, rot)) =
            frame_pin_lib(p, n, c.position, c.rotation, c.side == Side::Bottom)
        else {
            continue;
        };
        let shape = p
            .shape_on(0, n)
            .or_else(|| p.shape_on(n.saturating_sub(1), n))
            .or_else(|| (0..n).find_map(|i| p.shape_on(i, n)))
            .expect("frame_pin found a shape");
        let board_at = pt(p.position) + pad_geom(shape, p.rotation, 0).offset;
        pins.push(PackagePin {
            name: p.name.clone(),
            at,
            std: dict.std_id(e),
            rot,
            thru: p.hole.is_some(),
            pad: p.id,
            board_at,
        });
    }
    // unnamed pins after the named ones (RefEDA's ODB++ package / toeprint order, oracle R20261103T2107)
    pins.sort_by(|a, b| {
        (a.name.is_empty().cmp(&b.name.is_empty()))
            .then_with(|| natural_cmp(&a.name, &b.name))
            .then(a.at.x.cmp(&b.at.x))
    });
    pins
}

/// Package key: pin geometry on a 1 µm grid (instances of one footprint at different rotations differ by
/// rounding only).
type PkgKey = Vec<(String, Nm, Nm, usize, i32, bool)>;

fn pkg_key(pins: &[PackagePin]) -> PkgKey {
    let g = |v: Nm| (v as f64 / 1000.0).round() as Nm;
    pins.iter()
        .map(|p| {
            (
                p.name.clone(),
                g(p.at.x),
                g(p.at.y),
                p.std,
                p.rot / 10,
                p.thru,
            )
        })
        .collect()
}

// ---------------------------------------------------------------- features

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Usage {
    Termination,
    Via,
    None,
}

impl Usage {
    fn text(self) -> &'static str {
        match self {
            Usage::Termination => "TERMINATION",
            Usage::Via => "VIA",
            Usage::None => "NONE",
        }
    }
}

fn write_layer_feature(
    out: &mut Vec<u8>,
    board: &Board,
    layer_name: &str,
    img: &LayerImage,
    dict: &mut Dict,
) {
    // Group primitives into sets by (polarity run, net, usage), in first-seen order: sets of a later polarity run
    // come after every set of the earlier run, so clear features still cut what precedes them.
    let mut order: Vec<(usize, Option<NetId>, Usage)> = Vec::new();
    let mut groups: HashMap<(usize, Option<NetId>, Usage), Vec<&Prim>> = HashMap::new();
    let mut run = 0usize;
    let mut dark = true;
    let mut run_dark = vec![true];
    for p in &img.prims {
        let (net, usage) = match p {
            Prim::Polarity { dark: d } => {
                if *d != dark {
                    dark = *d;
                    run += 1;
                    run_dark.push(dark);
                }
                continue;
            }
            Prim::Flash { ap, net, .. } => (
                *net,
                match img.apertures.list[*ap as usize].1 {
                    ApFunc::ViaPad => Usage::Via,
                    ApFunc::SmdPad | ApFunc::ComponentPad => Usage::Termination,
                    _ => Usage::None,
                },
            ),
            Prim::Line { net, .. } | Prim::Arc { net, .. } | Prim::Region { net, .. } => {
                (*net, Usage::None)
            }
        };
        let net = if img.copper { net } else { None };
        groups
            .entry((run, net, usage))
            .or_insert_with(|| {
                order.push((run, net, usage));
                Vec::new()
            })
            .push(p);
    }
    open(out, 6, "LayerFeature");
    a_str(out, "layerRef", layer_name);
    out.push(b'>');
    for key in order {
        let prims = &groups[&key];
        open(out, 7, "Set");
        if let Some(name) = board.net_name(key.1) {
            a_str(out, "net", name);
        }
        if !run_dark[key.0] {
            a_str(out, "polarity", "NEGATIVE");
        }
        if img.copper {
            a_str(out, "padUsage", key.2.text());
        }
        out.push(b'>');
        for p in prims {
            if let Prim::Flash { ap, at, pad, .. } = p {
                let (e, rot) =
                    std_entry(img.apertures.list[*ap as usize].0, &img.apertures.outlines);
                let id = dict.std_id(e);
                open(out, 8, "Pad");
                out.push(b'>');
                xform_rot(out, 9, rot, false);
                location(out, 9, *at);
                open(out, 9, "StandardPrimitiveRef");
                a_str(out, "id", &format!("PRIM_{}", id + 1));
                out.extend_from_slice(b"/>");
                if let Some(pp) = pad.filter(|_| img.copper).and_then(|id| board.pad(id)) {
                    if let Some(c) = pp.component.and_then(|c| board.component(c)) {
                        open(out, 9, "PinRef");
                        a_str(out, "pin", &pp.name);
                        a_str(out, "componentRef", &c.designator);
                        out.extend_from_slice(b"/>");
                    }
                }
                close(out, 8, "Pad");
            }
            // mask / paste opening of a custom-shape pad: RefEDA writes it as the pin's pad with a contour standard
            // primitive (POLYLINE entry, relative to the pad position) – oracle refout, two corpus boards
            if let Some((pp, pts)) = custom_opening(board, img, p) {
                let at = pt(pp.position);
                let rel: Vec<Pt> = pts.iter().map(|v| v.p - at).collect();
                let id = dict.std_id(StdEntry::Contour(vec![rel]));
                open(out, 8, "Pad");
                out.push(b'>');
                xform_rot(out, 9, 0, false);
                location(out, 9, at);
                open(out, 9, "StandardPrimitiveRef");
                a_str(out, "id", &format!("PRIM_{}", id + 1));
                out.extend_from_slice(b"/>");
                if let Some(c) = pp.component.and_then(|c| board.component(c)) {
                    open(out, 9, "PinRef");
                    a_str(out, "pin", &pp.name);
                    a_str(out, "componentRef", &c.designator);
                    out.extend_from_slice(b"/>");
                }
                close(out, 8, "Pad");
            }
        }
        for p in prims {
            let width = |ap: u32| match img.apertures.list[ap as usize].0 {
                ApShape::Circle(d) => d,
                _ => 0,
            };
            match p {
                Prim::Flash { .. } | Prim::Polarity { .. } => continue,
                Prim::Region { .. } if custom_opening(board, img, p).is_some() => continue,
                Prim::Line { ap, a, b, .. } => {
                    let ld = dict.line_id(width(*ap));
                    open(out, 8, "Features");
                    out.push(b'>');
                    open(out, 9, "Line");
                    a_mm(out, "startX", a.x);
                    a_mm(out, "startY", a.y);
                    a_mm(out, "endX", b.x);
                    a_mm(out, "endY", b.y);
                    out.push(b'>');
                    line_desc_ref(out, 10, ld);
                    close(out, 9, "Line");
                }
                Prim::Arc {
                    ap,
                    start,
                    end,
                    center,
                    ccw,
                    ..
                } => {
                    let ld = dict.line_id(width(*ap));
                    open(out, 8, "Features");
                    out.push(b'>');
                    open(out, 9, "Arc");
                    a_mm(out, "startX", start.x);
                    a_mm(out, "startY", start.y);
                    a_mm(out, "endX", end.x);
                    a_mm(out, "endY", end.y);
                    a_mm(out, "centerX", center.x);
                    a_mm(out, "centerY", center.y);
                    a_str(out, "clockwise", if *ccw { "false" } else { "true" });
                    out.push(b'>');
                    line_desc_ref(out, 10, ld);
                    close(out, 9, "Arc");
                }
                Prim::Region { pts, .. } => {
                    open(out, 8, "Features");
                    out.push(b'>');
                    open(out, 9, "Contour");
                    out.push(b'>');
                    polygon(out, 10, "Polygon", pts);
                    close(out, 9, "Contour");
                }
            }
            close(out, 8, "Features");
        }
        close(out, 7, "Set");
    }
    close(out, 6, "LayerFeature");
}

/// The pad and outline of a custom-shape pad's mask / paste opening region (straight edges only), else `None`.
fn custom_opening<'a>(
    board: &'a Board,
    img: &LayerImage,
    p: &'a Prim,
) -> Option<(&'a tr_model::Pad, &'a [RVert])> {
    match p {
        Prim::Region {
            pts, pad: Some(id), ..
        } if !img.copper && pts.iter().all(|v| v.arc.is_none()) => {
            board.pad(*id).map(|pp| (pp, pts.as_slice()))
        }
        _ => None,
    }
}

fn line_desc_ref(out: &mut Vec<u8>, ind: usize, id: usize) {
    open(out, ind, "LineDescRef");
    a_str(out, "id", &format!("LINE_{}", id + 1));
    out.extend_from_slice(b"/>");
}

/// One `LayerFeature` on drill guide `layer` with the holes / slots of `sets` (numbered across the sets).
fn write_drill_feature(out: &mut Vec<u8>, layer: &str, sets: &[&crate::excellon::DrillSet]) {
    open(out, 6, "LayerFeature");
    a_str(out, "layerRef", layer);
    out.push(b'>');
    let mut k = 0usize;
    for set in sets {
        write_drill_sets(out, set, &mut k);
    }
    close(out, 6, "LayerFeature");
}

fn write_drill_sets(out: &mut Vec<u8>, set: &crate::excellon::DrillSet, k: &mut usize) {
    for ((dia, func), hits) in &set.tools {
        let plating = match (set.plated(), func) {
            (false, _) => "NONPLATED",
            (true, DrillFunc::ViaDrill) => "VIA",
            (true, _) => "PLATED",
        };
        open(out, 7, "Set");
        out.push(b'>');
        for h in hits {
            *k += 1;
            let k = *k;
            match h {
                Hit::Drill(p) => {
                    open(out, 8, "Hole");
                    a_str(out, "name", &format!("H{k}"));
                    a_mm(out, "diameter", *dia);
                    a_str(out, "platingStatus", plating);
                    a_str(out, "plusTol", "0");
                    a_str(out, "minusTol", "0");
                    a_mm(out, "x", p.x);
                    a_mm(out, "y", p.y);
                    out.extend_from_slice(b"/>");
                }
                Hit::Slot(a, b) => {
                    // Slot = oval of length |ab| + diameter, centred between the ends, rotated along ab.
                    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                    let len = (dx * dx + dy * dy).sqrt().round() as Nm;
                    let rot = mdeg(dy.atan2(dx).to_degrees());
                    let mid = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
                    open(out, 8, "SlotCavity");
                    a_str(out, "name", &format!("S{k}"));
                    a_str(out, "platingStatus", plating);
                    a_str(out, "plusTol", "0");
                    a_str(out, "minusTol", "0");
                    out.push(b'>');
                    xform_rot(out, 9, rot, false);
                    location(out, 9, mid);
                    open(out, 9, "Oval");
                    a_mm(out, "width", len + dia);
                    a_mm(out, "height", *dia);
                    out.extend_from_slice(b"/>");
                    close(out, 8, "SlotCavity");
                }
            }
        }
        close(out, 7, "Set");
    }
}

fn write_std_entry(out: &mut Vec<u8>, e: &StdEntry) {
    match e {
        StdEntry::Circle(d) => {
            open(out, 4, "Circle");
            a_mm(out, "diameter", *d);
            out.extend_from_slice(b"/>");
        }
        StdEntry::RectCenter(w, h) => {
            open(out, 4, "RectCenter");
            a_mm(out, "width", *w);
            a_mm(out, "height", *h);
            out.extend_from_slice(b"/>");
        }
        StdEntry::Oval(w, h) => {
            open(out, 4, "Oval");
            a_mm(out, "width", *w);
            a_mm(out, "height", *h);
            out.extend_from_slice(b"/>");
        }
        StdEntry::RectRound(w, h, r) => {
            open(out, 4, "RectRound");
            a_mm(out, "width", *w);
            a_mm(out, "height", *h);
            a_mm(out, "radius", *r);
            for c in ["upperRight", "upperLeft", "lowerRight", "lowerLeft"] {
                a_str(out, c, "true");
            }
            out.extend_from_slice(b"/>");
        }
        StdEntry::Donut(o, i) => {
            open(out, 4, "Donut");
            a_str(out, "shape", "ROUND");
            a_mm(out, "outerDiameter", *o);
            a_mm(out, "innerDiameter", *i);
            out.extend_from_slice(b"/>");
        }
        StdEntry::Contour(cs) => {
            open(out, 4, "Contour");
            out.push(b'>');
            for (i, c) in cs.iter().enumerate() {
                polygon(
                    out,
                    5,
                    if i == 0 { "Polygon" } else { "Cutout" },
                    &pts_rverts(c),
                );
            }
            close(out, 4, "Contour");
        }
    }
}

// ---------------------------------------------------------------- document

/// Result of [`ipc2581`]: the document plus everything it could not represent.
pub struct Ipc2581 {
    pub bytes: Vec<u8>,
    pub skipped: BTreeMap<&'static str, usize>,
}

/// Write the IPC-2581C document of `board` (fabrication + assembly data, one step).
pub fn ipc2581(board: &Board, variant: &Variant, opts: &Ipc2581Options) -> Ipc2581 {
    ipc2581_cached(board, variant, opts, None)
}

pub(crate) fn ipc2581_cached(
    board: &Board,
    variant: &Variant,
    opts: &Ipc2581Options,
    cache: Option<&crate::ImageCache>,
) -> Ipc2581 {
    let n = board.copper_count();
    let drills = drill_sets(board);
    let layers = ipc_layers_with(board, &drills);
    let cu = |i: u8| ipc_copper_name(board, i);
    let step = "board";
    let bom_name = "bom";
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut dict = Dict::default();

    // Body first (dictionaries are filled while writing it), header afterwards.
    let mut body: Vec<u8> = Vec::with_capacity(1 << 20);

    // --- Packages / components
    let (packages, comp_pkg) = build_packages(board, &mut dict, opts.footprints.as_deref(), true);

    // --- CadData
    open(&mut body, 1, "Ecad");
    a_str(&mut body, "name", board.name());
    body.push(b'>');
    open(&mut body, 2, "CadHeader");
    a_str(&mut body, "units", "MILLIMETER");
    body.extend_from_slice(b"/>");
    open(&mut body, 2, "CadData");
    body.push(b'>');
    for l in &layers {
        open(&mut body, 3, "Layer");
        a_str(&mut body, "name", &l.name);
        a_str(&mut body, "layerFunction", l.function);
        a_str(&mut body, "side", l.side);
        a_str(&mut body, "polarity", "POSITIVE");
        match l.source {
            LayerSource::DrillPair(a, b) => {
                body.push(b'>');
                open(&mut body, 4, "Span");
                a_str(&mut body, "fromLayer", &cu(a - 1));
                a_str(&mut body, "toLayer", &cu(b - 1));
                body.extend_from_slice(b"/>");
                close(&mut body, 3, "Layer");
            }
            _ => body.extend_from_slice(b"/>"),
        }
    }
    // Stack-up: like RefEDA's export, one StackupLayer per listed layer in layer-list order (copper / dielectric
    // thickness from the stack, the solder-mask coat on SOLDERMASK, 0 for paste / legend / document / drill layers);
    // overall thickness = their sum (incl. both mask coats – 3 corpus boards, oracle refout)
    {
        let st = board.stackup();
        let diels = dielectric_layers(board);
        let thick = |e: &StackEntry| match e {
            StackEntry::Copper { thickness, .. } | StackEntry::Dielectric { thickness, .. } => {
                nm(*thickness)
            }
        };
        let layer_thick = |l: &IpcLayer| -> Nm {
            match l.source {
                LayerSource::Image(OutLayer::Copper(i)) => st.copper(i).map(thick).unwrap_or(0),
                LayerSource::Image(OutLayer::Mask(s)) => {
                    st.solder_mask_coat(s).map(|c| nm(c.thickness)).unwrap_or(0)
                }
                LayerSource::Dielectric => diels
                    .iter()
                    .find(|d| d.1 == l.name)
                    .and_then(|d| st.entries.get(d.0))
                    .map(thick)
                    .unwrap_or(0),
                _ => 0,
            }
        };
        let total: Nm = layers.iter().map(layer_thick).sum();
        open(&mut body, 3, "Stackup");
        a_str(&mut body, "name", "Stackup");
        a_mm(&mut body, "overallThickness", total);
        a_str(&mut body, "tolPlus", "0");
        a_str(&mut body, "tolMinus", "0");
        a_str(&mut body, "whereMeasured", "OTHER");
        body.push(b'>');
        open(&mut body, 4, "StackupGroup");
        a_str(&mut body, "name", &format!("{step}_AllStackupLayers"));
        a_mm(&mut body, "thickness", total);
        a_str(&mut body, "tolPlus", "0");
        a_str(&mut body, "tolMinus", "0");
        body.push(b'>');
        for (k, l) in layers.iter().enumerate() {
            open(&mut body, 5, "StackupLayer");
            a_str(&mut body, "layerOrGroupRef", &l.name);
            a_mm(&mut body, "thickness", layer_thick(l));
            a_str(&mut body, "tolPlus", "0");
            a_str(&mut body, "tolMinus", "0");
            a_int(&mut body, "sequence", k as i64 + 1);
            body.extend_from_slice(b"/>");
        }
        close(&mut body, 4, "StackupGroup");
        close(&mut body, 3, "Stackup");
    }

    open(&mut body, 3, "Step");
    a_str(&mut body, "name", step);
    body.push(b'>');
    let origin = pt(board.origin());
    open(&mut body, 4, "Datum");
    a_mm(&mut body, "x", origin.x);
    a_mm(&mut body, "y", origin.y);
    body.extend_from_slice(b"/>");
    // Profile
    open(&mut body, 4, "Profile");
    body.push(b'>');
    let prof = crate::regions::board_profile(board);
    for k in &prof.report {
        *skipped.entry(k).or_default() += 1;
    }
    polygon(&mut body, 5, "Polygon", &prof.outer);
    for c in &prof.cutouts {
        polygon(&mut body, 5, "Cutout", c);
    }
    close(&mut body, 4, "Profile");
    // Packages
    for p in &packages {
        open(&mut body, 4, "Package");
        a_str(&mut body, "name", &p.name);
        a_str(&mut body, "type", "OTHER");
        if let Some(first) = p.pins.first() {
            a_str(&mut body, "pinOne", &first.name);
        }
        if p.height > 0 {
            a_mm(&mut body, "height", p.height);
        }
        body.push(b'>');
        // Outline: the body outline when the model has one, else the pin extent box (`Package::pin_box`).
        let (x0, y0, x1, y1) = p.pin_box(&dict);
        let ld = dict.line_id(100_000);
        open(&mut body, 5, "Outline");
        body.push(b'>');
        let pin_box = [
            Pt::new(x0, y0),
            Pt::new(x1, y0),
            Pt::new(x1, y1),
            Pt::new(x0, y1),
        ];
        let ol: &[Pt] = p.outline.as_deref().unwrap_or(&pin_box);
        polygon(&mut body, 6, "Polygon", &pts_rverts(ol));
        line_desc_ref(&mut body, 6, ld);
        close(&mut body, 5, "Outline");
        for q in &p.pins {
            open(&mut body, 5, "Pin");
            a_str(&mut body, "number", &q.name);
            a_str(&mut body, "type", if q.thru { "THRU" } else { "SURFACE" });
            body.push(b'>');
            xform_rot(&mut body, 6, q.rot, false);
            location(&mut body, 6, q.at);
            open(&mut body, 6, "StandardPrimitiveRef");
            a_str(&mut body, "id", &format!("PRIM_{}", q.std + 1));
            body.extend_from_slice(b"/>");
            close(&mut body, 5, "Pin");
        }
        close(&mut body, 4, "Package");
    }
    // Components
    for (c, k, _) in &comp_pkg {
        let p = &packages[*k];
        let thru = p.pins.iter().any(|q| q.thru);
        let smd = p.pins.iter().any(|q| !q.thru);
        open(&mut body, 4, "Component");
        a_str(&mut body, "refDes", &c.designator);
        a_str(&mut body, "packageRef", &p.name);
        // RefEDA's own IPC-2581 export (oracle R20261103T0407, 214 components): part = the package name, written
        // before layerRef
        a_str(&mut body, "part", &p.name);
        a_str(
            &mut body,
            "layerRef",
            &cu(if c.side == Side::Top { 0 } else { n - 1 }),
        );
        a_str(
            &mut body,
            "mountType",
            match (smd, thru) {
                (true, false) => "SMT",
                (false, true) => "THMT",
                _ => "OTHER",
            },
        );
        body.push(b'>');
        xform_rot(
            &mut body,
            5,
            component_xform_mdeg(c),
            c.side == Side::Bottom,
        );
        location(&mut body, 5, pt(c.position));
        close(&mut body, 4, "Component");
    }
    // Logical nets
    {
        let mut by_net: BTreeMap<NetId, Vec<(&str, &str)>> = BTreeMap::new();
        for p in board.pads().iter() {
            if let (Some(net), Some(c)) = (p.net, p.component.and_then(|c| board.component(c))) {
                by_net
                    .entry(net)
                    .or_default()
                    .push((c.designator.as_str(), p.name.as_str()));
            }
        }
        for net in board.nets().iter() {
            open(&mut body, 4, "LogicalNet");
            a_str(&mut body, "name", &net.name);
            let pins = by_net.get_mut(&net.id);
            match pins {
                None => body.extend_from_slice(b"/>"),
                Some(pins) => {
                    pins.sort_by(|a, b| natural_cmp(a.0, b.0).then_with(|| natural_cmp(a.1, b.1)));
                    body.push(b'>');
                    for (c, pin) in pins.iter() {
                        open(&mut body, 5, "PinRef");
                        a_str(&mut body, "pin", pin);
                        a_str(&mut body, "componentRef", c);
                        body.extend_from_slice(b"/>");
                    }
                    close(&mut body, 4, "LogicalNet");
                }
            }
        }
    }
    // Layer features; the paste layers leave out the parts the variant does not fit, as in the Gerber files
    let omit = variant.not_fitted_ids(board);
    for l in &layers {
        if let LayerSource::Image(ol) = l.source {
            let mut img = crate::fab_layer_image_cached(
                board,
                ol,
                &crate::FabOptions {
                    silk_clip: opts.silk_clip,
                },
                &omit,
                cache,
            );
            // RefEDA's IPC-2581 lists the pad of every unplated hole on each copper layer it spans, also when the hole
            // swallows the land (refout R20261107T0308: the mounting-hole pads of all 3 corpus boards on every copper
            // layer) – same set as the Gerber copper files (flash_npth_pads), which the shared image leaves out.
            crate::image::flash_npth_pads(&mut img, board, ol);
            for (k, v) in &img.skipped {
                *skipped.entry(k).or_default() += v;
            }
            if !img.prims.is_empty() {
                write_layer_feature(&mut body, board, &l.name, &img, &mut dict);
            }
        }
    }
    for d in &drills {
        for (k, v) in &d.skipped {
            *skipped.entry(k).or_default() += v;
        }
    }
    for l in &layers {
        if let LayerSource::DrillPair(a, b) = l.source {
            let sets: Vec<_> = drills
                .iter()
                .filter(|d| d.span.layers(n) == (a, b) && !d.tools.is_empty())
                .collect();
            if !sets.is_empty() {
                write_drill_feature(&mut body, &l.name, &sets);
            }
        }
    }
    close(&mut body, 3, "Step");
    close(&mut body, 2, "CadData");
    close(&mut body, 1, "Ecad");

    // --- BOM
    let mut bom: Vec<u8> = Vec::new();
    let lines = bom_lines(board, variant);
    open(&mut bom, 1, "Bom");
    a_str(&mut bom, "name", bom_name);
    bom.push(b'>');
    open(&mut bom, 2, "BomHeader");
    a_str(&mut bom, "assembly", board.name());
    a_str(&mut bom, "revision", "1");
    bom.push(b'>');
    open(&mut bom, 3, "StepRef");
    a_str(&mut bom, "name", step);
    bom.extend_from_slice(b"/>");
    close(&mut bom, 2, "BomHeader");
    let by_desig: HashMap<&str, (&Component, usize)> = comp_pkg
        .iter()
        .map(|(c, k, _)| (c.designator.as_str(), (*c, *k)))
        .collect();
    for (i, l) in lines.iter().enumerate() {
        let pin_count = l
            .designators
            .first()
            .and_then(|d| by_desig.get(d.as_str()))
            .map(|(_, k)| packages[*k].pins.len())
            .unwrap_or(0);
        open(&mut bom, 2, "BomItem");
        a_str(
            &mut bom,
            "OEMDesignNumberRef",
            &format!("{}|{}|{}", i + 1, l.value, l.footprint),
        );
        a_int(&mut bom, "quantity", l.designators.len() as i64);
        a_int(&mut bom, "pinCount", pin_count as i64);
        a_str(&mut bom, "category", "ELECTRICAL");
        bom.push(b'>');
        for d in &l.designators {
            let Some((c, k)) = by_desig.get(d.as_str()) else {
                continue;
            };
            open(&mut bom, 3, "RefDes");
            a_str(&mut bom, "name", d);
            a_str(&mut bom, "packageRef", &packages[*k].name);
            a_str(
                &mut bom,
                "populate",
                if l.fitted { "true" } else { "false" },
            );
            a_str(
                &mut bom,
                "layerRef",
                &cu(if c.side == Side::Top { 0 } else { n - 1 }),
            );
            bom.extend_from_slice(b"/>");
        }
        open(&mut bom, 3, "Characteristics");
        a_str(&mut bom, "category", "ELECTRICAL");
        bom.push(b'>');
        let mut chars: Vec<(&str, &str)> = vec![("Value", &l.value)];
        chars.extend(l.params.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        for (k, v) in chars {
            open(&mut bom, 4, "Textual");
            a_str(&mut bom, "definitionSource", "TRACETIUM");
            a_str(&mut bom, "textualCharacteristicName", k);
            a_str(&mut bom, "textualCharacteristicValue", v);
            bom.extend_from_slice(b"/>");
        }
        close(&mut bom, 3, "Characteristics");
        close(&mut bom, 2, "BomItem");
    }
    close(&mut bom, 1, "Bom");

    // --- Header (Content + logistics + history), now that the dictionaries are complete.
    let mut out: Vec<u8> = Vec::with_capacity(body.len() + bom.len() + 64 * 1024);
    out.extend_from_slice(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<IPC-2581");
    a_str(&mut out, "revision", "C");
    a_str(&mut out, "xmlns", NAMESPACE);
    a_str(
        &mut out,
        "xmlns:xsi",
        "http://www.w3.org/2001/XMLSchema-instance",
    );
    out.push(b'>');
    open(&mut out, 1, "Content");
    a_str(&mut out, "roleRef", "Owner");
    out.push(b'>');
    open(&mut out, 2, "FunctionMode");
    a_str(&mut out, "mode", opts.mode);
    a_str(&mut out, "level", "3");
    out.extend_from_slice(b"/>");
    open(&mut out, 2, "StepRef");
    a_str(&mut out, "name", step);
    out.extend_from_slice(b"/>");
    for l in &layers {
        open(&mut out, 2, "LayerRef");
        a_str(&mut out, "name", &l.name);
        out.extend_from_slice(b"/>");
    }
    open(&mut out, 2, "BomRef");
    a_str(&mut out, "name", bom_name);
    out.extend_from_slice(b"/>");
    open(&mut out, 2, "DictionaryStandard");
    a_str(&mut out, "units", "MILLIMETER");
    out.push(b'>');
    for (i, e) in dict.std.iter().enumerate() {
        open(&mut out, 3, "EntryStandard");
        a_str(&mut out, "id", &format!("PRIM_{}", i + 1));
        out.push(b'>');
        write_std_entry(&mut out, e);
        close(&mut out, 3, "EntryStandard");
    }
    close(&mut out, 2, "DictionaryStandard");
    open(&mut out, 2, "DictionaryLineDesc");
    a_str(&mut out, "units", "MILLIMETER");
    out.push(b'>');
    let mut lds: Vec<(usize, Nm)> = dict.lines.iter().map(|(w, i)| (*i, *w)).collect();
    lds.sort();
    for (i, w) in lds {
        open(&mut out, 3, "EntryLineDesc");
        a_str(&mut out, "id", &format!("LINE_{}", i + 1));
        out.push(b'>');
        open(&mut out, 4, "LineDesc");
        a_str(&mut out, "lineEnd", "ROUND");
        a_mm(&mut out, "lineWidth", w);
        out.extend_from_slice(b"/>");
        close(&mut out, 3, "EntryLineDesc");
    }
    close(&mut out, 2, "DictionaryLineDesc");
    close(&mut out, 1, "Content");
    open(&mut out, 1, "LogisticHeader");
    out.push(b'>');
    open(&mut out, 2, "Role");
    a_str(&mut out, "id", "Owner");
    a_str(&mut out, "roleFunction", "SENDER");
    out.extend_from_slice(b"/>");
    open(&mut out, 2, "Enterprise");
    a_str(&mut out, "id", "Enterprise");
    a_str(&mut out, "code", &opts.enterprise);
    out.extend_from_slice(b"/>");
    open(&mut out, 2, "Person");
    a_str(&mut out, "name", "Designer");
    a_str(&mut out, "enterpriseRef", "Enterprise");
    a_str(&mut out, "roleRef", "Owner");
    out.extend_from_slice(b"/>");
    close(&mut out, 1, "LogisticHeader");
    let date = opts
        .creation_date
        .clone()
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
    open(&mut out, 1, "HistoryRecord");
    a_str(&mut out, "number", "1");
    a_str(&mut out, "origination", &date);
    a_str(&mut out, "software", "Tracetium");
    a_str(&mut out, "lastChange", &date);
    out.push(b'>');
    open(&mut out, 2, "FileRevision");
    a_str(&mut out, "fileRevisionId", "1");
    a_str(&mut out, "comment", "");
    out.push(b'>');
    open(&mut out, 3, "SoftwarePackage");
    a_str(&mut out, "name", "Tracetium");
    a_str(&mut out, "revision", &opts.software_version);
    a_str(&mut out, "vendor", "Tracetium");
    out.push(b'>');
    open(&mut out, 4, "Certification");
    a_str(&mut out, "certificationStatus", "SELFTEST");
    out.extend_from_slice(b"/>");
    close(&mut out, 3, "SoftwarePackage");
    close(&mut out, 2, "FileRevision");
    close(&mut out, 1, "HistoryRecord");
    out.extend_from_slice(&bom);
    out.extend_from_slice(&body);
    out.extend_from_slice(b"\n</IPC-2581>\n");
    Ipc2581 {
        bytes: out,
        skipped,
    }
}

/// [`ipc2581`] as an [`OutFile`] (`board.xml`).
pub fn ipc2581_file(board: &Board, variant: &Variant, opts: &Ipc2581Options) -> OutFile {
    ipc2581_file_cached(board, variant, opts, None)
}

pub(crate) fn ipc2581_file_cached(
    board: &Board,
    variant: &Variant,
    opts: &Ipc2581Options,
    cache: Option<&crate::ImageCache>,
) -> OutFile {
    let r = ipc2581_cached(board, variant, opts, cache);
    OutFile {
        name: "ipc2581.xml".into(),
        bytes: r.bytes,
        skipped: r.skipped.into_iter().collect(),
    }
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn escaping() {
        let mut v = Vec::new();
        esc(&mut v, "A,B*C <&> \"q\" 'a'\tx\u{1}");
        assert_eq!(
            String::from_utf8(v).unwrap(),
            "A,B*C &lt;&amp;&gt; &quot;q&quot; &apos;a&apos;&#9;x "
        );
    }

    #[test]
    fn degrees_exact() {
        let mut v = Vec::new();
        a_deg(&mut v, "r", 45_500);
        a_deg(&mut v, "r", 90_000);
        a_deg(&mut v, "r", 1);
        assert_eq!(
            String::from_utf8(v).unwrap(),
            " r=\"45.5\" r=\"90\" r=\"0.001\""
        );
    }

    #[test]
    fn std_entries() {
        assert_eq!(
            std_entry(
                ApShape::RotObround {
                    w: 3,
                    h: 1,
                    rot: 30_000
                },
                &[]
            ),
            (StdEntry::Oval(3, 1), 30_000)
        );
        assert_eq!(
            std_entry(ApShape::Rect(2, 1), &[]),
            (StdEntry::RectCenter(2, 1), 0)
        );
    }

    #[test]
    fn polygon_closes() {
        let mut v = Vec::new();
        polygon(
            &mut v,
            0,
            "Polygon",
            &[
                RVert::line(Pt::new(0, 0)),
                RVert {
                    p: Pt::new(1_000_000, 0),
                    arc: Some((Pt::new(1_000_000, 500_000), true)),
                },
                RVert::line(Pt::new(1_000_000, 1_000_000)),
            ],
        );
        let s = String::from_utf8(v).unwrap();
        assert!(s.contains(
            "<PolyStepCurve x=\"1\" y=\"1\" centerX=\"1\" centerY=\"0.5\" clockwise=\"false\"/>"
        ));
        assert!(s
            .trim_end()
            .ends_with("<PolyStepSegment x=\"0\" y=\"0\"/>\n</Polygon>"));
    }

    #[test]
    fn synthetic_document_is_deterministic() {
        let b = crate::synth::synth_board(3, 4, 400);
        let a = ipc2581(&b, &Variant::default(), &Default::default());
        let c = ipc2581(&b, &Variant::default(), &Default::default());
        assert_eq!(a.bytes, c.bytes);
        let s = std::str::from_utf8(&a.bytes).unwrap();
        assert!(s.starts_with("<?xml"));
        assert!(s.contains("<Span fromLayer=\"Top Layer\" toLayer=\"Bottom Layer\"/>"));
    }

    /// Package outline = body outline mapped into the package frame: placing it again (rotate, mirror X for the
    /// bottom, translate – RefEDA's IPC-2581 Xform order) gives back the board outline; the pin-box
    /// fallback is used without a body.
    #[test]
    fn package_outline_round_trip() {
        use tr_model::{mm, BodyModel, Contour, Layer, PadShape, Point, Rect};
        let mut b = Board::builder(2, mm(1.6));
        let at = Point::mm(10.0, 20.0);
        let c = b.add_component("U1", "SO8", at, 30.0, Side::Bottom);
        b.add_smd_pad(
            Some(c),
            "1",
            at + Point::mm(1.0, 0.0),
            Layer::Copper(1),
            PadShape::round(mm(0.5)),
            None,
        );
        let body = b.add_body(
            Some(c),
            Layer::Overlay(Side::Bottom),
            Side::Bottom,
            BodyModel::Extruded,
            at,
            [0.0; 3],
            0,
        );
        let world = Contour::rect(Rect::new(
            at - Point::mm(2.0, 3.0),
            at + Point::mm(2.5, 3.0),
        ))
        .rotated(at, 30.0);
        b.body_mut(body).unwrap().outline = world.clone();
        let c2 = b.add_component("R1", "R0603", Point::mm(40.0, 5.0), 0.0, Side::Top);
        b.add_smd_pad(
            Some(c2),
            "1",
            Point::mm(40.0, 5.0),
            Layer::Copper(0),
            PadShape::round(mm(0.5)),
            None,
        );
        let board = b.build();
        let comp = board.component(c).unwrap();
        let ol = package_outline(&board, comp).unwrap();
        assert_eq!(ol.len(), 4);
        // RefEDA's Xform: rotate by the component Xform rotation (180° − 30° for this bottom part), then mirror X,
        // then translate
        assert_eq!(component_xform_mdeg(comp), 150_000);
        let a = 150f64.to_radians();
        let mut back: Vec<(f64, f64)> = ol
            .iter()
            .map(|q| {
                let (x, y) = (q.x as f64, q.y as f64);
                let (rx, ry) = (x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos());
                (-rx + 10e6, ry + 20e6)
            })
            .collect();
        let mut want: Vec<(f64, f64)> = world
            .flatten(1)
            .iter()
            .map(|q| (crate::geom::nm(q.x) as f64, crate::geom::nm(q.y) as f64))
            .collect();
        let key = |p: &(f64, f64)| ((p.0 / 10.0).round() as i64, (p.1 / 10.0).round() as i64);
        back.sort_by_key(key);
        want.sort_by_key(key);
        for (p, q) in back.iter().zip(&want) {
            assert!(
                (p.0 - q.0).abs() < 2.0 && (p.1 - q.1).abs() < 2.0,
                "{p:?} vs {q:?}"
            );
        }
        assert!(package_outline(&board, board.component(c2).unwrap()).is_none());
        let mut d = Dict::default();
        let (pk, _) = build_packages(&board, &mut d, None, false);
        assert_eq!(pk.iter().filter(|p| p.outline.is_some()).count(), 1);
    }
}
