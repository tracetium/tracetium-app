//! Assembly outputs: pick-and-place CSV and BOM CSV (DESIGN §5).
//!
//! CSV follows RFC 4180: CRLF line ends, fields quoted only when they contain `,` `"` CR or LF,
//! embedded quotes doubled. Coordinates in mm with exactly 4 decimals (from integer nm, no float).

use std::cmp::Ordering;
use std::collections::BTreeSet;
use tr_model::{Board, Component, Coord, HoleKind, Pad, PadShape, Point, Rect, Side};

use crate::geom::{coord, mdeg, nm, rot, Nm};
use crate::gerber::ApShape;
use crate::pads::{pad_geom, PadAp};

/// Assembly variant: designators that are **not fitted**. tr-model has no variants yet (MODEL_REQUESTS #9), so the
/// caller supplies them; the default variant fits everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variant {
    pub not_fitted: BTreeSet<String>,
}

impl Variant {
    pub fn fitted(&self, c: &Component) -> bool {
        !self.not_fitted.contains(&c.designator)
    }

    /// Ids of the board's components this variant does not fit (designators without a component are ignored).
    pub fn not_fitted_ids(
        &self,
        board: &Board,
    ) -> std::collections::HashSet<tr_model::ComponentId> {
        if self.not_fitted.is_empty() {
            return Default::default();
        }
        board
            .components()
            .iter()
            .filter(|c| !self.fitted(c))
            .map(|c| c.id)
            .collect()
    }
}

/// RFC 4180 field.
pub fn csv_field(out: &mut String, f: &str) {
    if f.contains([',', '"', '\r', '\n']) {
        out.push('"');
        for c in f.chars() {
            if c == '"' {
                out.push('"');
            }
            out.push(c);
        }
        out.push('"');
    } else {
        out.push_str(f);
    }
}

fn csv_row(out: &mut String, fields: &[&str]) {
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        csv_field(out, f);
    }
    out.push_str("\r\n");
}

/// Source library reference part name (R20261104T0307: RefEDA's ODB++ CMP writes the Comment, its IPC-2581
/// `Component@part` the package name – neither uses this any more): the source library reference
/// (`Component::parameters["LibReference"]`, tr-io-refeda since MODEL_REQUESTS #24) when present and not blank,
/// else the comment.
pub fn part_name(c: &Component) -> &str {
    c.parameters
        .get("LibReference")
        .map(|s| s.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(c.comment.as_str())
}

/// nm → mm with 4 decimals, exact integer arithmetic (rounds half away from zero at 0.1 µm).
pub fn mm4(nm: i64) -> String {
    let q = (nm.abs() + 50) / 100; // units of 0.1 µm
    let sign = if nm < 0 && q != 0 { "-" } else { "" };
    format!("{sign}{}.{:04}", q / 10_000, q % 10_000)
}

/// Millidegrees → degrees in [0, 360) with 3 decimals (trailing zeros kept for fixed columns).
pub fn deg3(mdeg: i32) -> String {
    let m = (mdeg as i64).rem_euclid(360_000);
    format!("{}.{:03}", m / 1000, m % 1000)
}

/// Natural order for designators: `R2 < R10 < R10A`, `C1 < R1`. Compares runs of digits numerically.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.as_bytes(), b.as_bytes());
    loop {
        match (x.first(), y.first()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let nx = x.iter().take_while(|c| c.is_ascii_digit()).count();
                let ny = y.iter().take_while(|c| c.is_ascii_digit()).count();
                let (dx, dy) = (&x[..nx], &y[..ny]);
                // Strip leading zeros, then compare by length, then lexically.
                let tx = &dx[dx.iter().take_while(|&&c| c == b'0').count()..];
                let ty = &dy[dy.iter().take_while(|&&c| c == b'0').count()..];
                let o = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if o != Ordering::Equal {
                    return o;
                }
                x = &x[nx..];
                y = &y[ny..];
            }
            (Some(c), Some(d)) => {
                let o = c.to_ascii_uppercase().cmp(&d.to_ascii_uppercase());
                if o != Ordering::Equal {
                    return o;
                }
                x = &x[1..];
                y = &y[1..];
            }
        }
    }
}

/// Which point of a part the pick-and-place file reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacePoint {
    /// The component reference point (`Component::position`).
    #[default]
    Reference,
    /// Centre of the exact bounding box of the part's pads – every copper layer the pad has on this board, plus the
    /// hole – the RefEDA "Center" convention (model request #7). Shape offsets, hole offsets, slots and custom
    /// shapes are taken with their sign (tr-model's `Pad::bbox` is a symmetric, conservative box). Parts without pads
    /// fall back to the reference point.
    PadCenter,
    /// Like [`PlacePoint::PadCenter`], but only the pad shape on the component's own outer copper layer (top layer
    /// for a top part, bottom layer for a bottom part) and the hole – the variant main's reference comparison asked
    /// to try (the model notes Round 11, "top-layer pad shape only").
    PadCenterSide,
    /// Centre of the bounding box of the pads' centre points (pad extents ignored) – what RefEDA's pick-and-place
    /// "Center-X/Y" columns report: R20261106T1809 against the standing RefEDA reference outputs of 3 corpus boards,
    /// all 498 lines equal with padless parts at the origin (PadCenter: 463; the differences were parts with unequal
    /// pad sizes – connectors, SOT / QFN with an exposed pad). Parts without pads: see
    /// [`PnpOptions::padless_at_origin`] (RefEDA writes 0 / 0).
    PadCentres,
    /// Like [`PlacePoint::PadCentres`], but the box stands in the axes of the part, not of the board. Both are the
    /// same for a part turned by a multiple of 90°. At any other angle the box of the board moves off the middle of
    /// a part whose pads are not symmetric (a SOT-23 at 45°: by 0.475 mm), this one turns with the part.
    PartCentre,
}

/// Exact bounding box (model units) of `pad`: the copper shape on every copper index in `layers` (indices where the
/// pad has no copper are skipped) plus the hole (diameter, slot length and offset, rotated with the pad). Empty
/// when neither exists.
pub fn pad_bbox_exact(pad: &Pad, copper_count: u8, layers: impl IntoIterator<Item = u8>) -> Rect {
    let mut r = Rect::EMPTY;
    let mut seen: Vec<&PadShape> = Vec::new();
    for i in layers {
        let Some(s) = pad.shape_on(i, copper_count) else {
            continue;
        };
        if seen.contains(&s) {
            continue;
        }
        seen.push(s);
        let g = pad_geom(s, pad.rotation, 0);
        let c = pad.position;
        let (ox, oy) = (coord(g.offset.x), coord(g.offset.y));
        match &g.ap {
            PadAp::Std(ap) => {
                if let Some((hx, hy)) = std_half_extent(*ap) {
                    let (hx, hy) = (coord(hx), coord(hy));
                    r.include(Point::new(c.x + ox - hx, c.y + oy - hy));
                    r.include(Point::new(c.x + ox + hx, c.y + oy + hy));
                }
            }
            PadAp::Outline(cs) => {
                if let Some(outer) = cs.first() {
                    for p in outer {
                        r.include(Point::new(c.x + ox + coord(p.x), c.y + oy + coord(p.y)));
                    }
                }
            }
        }
    }
    if let Some(h) = &pad.hole {
        let at = pad.position + rot(h.offset, pad.rotation);
        let d = h.diameter / 2;
        let (hx, hy) = match h.kind {
            HoleKind::Slot { length, rotation } => {
                let a = (pad.rotation + rotation).to_radians();
                let l = ((length - h.diameter).max(0) / 2) as f64;
                (
                    (l * a.cos().abs()).round() as Coord + d,
                    (l * a.sin().abs()).round() as Coord + d,
                )
            }
            HoleKind::Square => {
                let a = pad.rotation.to_radians();
                let e = (d as f64 * (a.cos().abs() + a.sin().abs())).round() as Coord;
                (e, e)
            }
            HoleKind::Round => (d, d),
        };
        if hx > 0 || hy > 0 {
            r.include(Point::new(at.x - hx, at.y - hy));
            r.include(Point::new(at.x + hx, at.y + hy));
        }
    }
    r
}

/// Half extents (x, y) in nm of a standard aperture as placed (rotation applied); `None` for macro references.
fn std_half_extent(ap: ApShape) -> Option<(Nm, Nm)> {
    let rotated = |hx: f64, hy: f64, extra: f64, rot: i32| {
        let a = (rot as f64 / 1000.0).to_radians();
        let (c, s) = (a.cos().abs(), a.sin().abs());
        (
            (hx * c + hy * s + extra).round() as Nm,
            (hx * s + hy * c + extra).round() as Nm,
        )
    };
    Some(match ap {
        ApShape::Circle(d) => (d / 2, d / 2),
        ApShape::Donut { outer, .. } => (outer / 2, outer / 2),
        ApShape::Rect(w, h) | ApShape::Obround(w, h) => (w / 2, h / 2),
        ApShape::RotRect { w, h, rot } => rotated(w as f64 / 2.0, h as f64 / 2.0, 0.0, rot),
        ApShape::RotObround { w, h, rot } => {
            rotated((w - h) as f64 / 2.0, 0.0, h as f64 / 2.0, rot)
        }
        ApShape::RoundRect { w, h, r, rot } => rotated(
            w as f64 / 2.0 - r as f64,
            h as f64 / 2.0 - r as f64,
            r as f64,
            rot,
        ),
        ApShape::Outline(_) => return None,
    })
}

/// Placement point of `c` per `which` (model units); parts without pads give the reference point.
pub fn place_point(board: &Board, c: &Component, which: PlacePoint) -> Point {
    pad_center(board, c, which).unwrap_or(c.position)
}

/// Pad-bounding-box centre of `c` per `which`; `None` for [`PlacePoint::Reference`] and for parts without pads.
pub fn pad_center(board: &Board, c: &Component, which: PlacePoint) -> Option<Point> {
    let n = board.copper_count();
    let side_layer = if c.side == Side::Bottom {
        n.saturating_sub(1)
    } else {
        0
    };
    // PartCentre: the pads turned back to the angle 0 of the part, and their centre turned with the part again
    let turn = match which {
        PlacePoint::PartCentre => c.rotation,
        _ => 0.0,
    };
    let mut r = Rect::EMPTY;
    for p in board.pads_of(c.id) {
        let b = match which {
            PlacePoint::Reference => return None,
            PlacePoint::PadCentres => Rect {
                min: p.position,
                max: p.position,
            },
            PlacePoint::PartCentre => {
                let at = p.position.rotated(c.position, -turn);
                Rect { min: at, max: at }
            }
            PlacePoint::PadCenter => pad_bbox_exact(p, n, 0..n.max(1)),
            PlacePoint::PadCenterSide => {
                if p.is_smd() {
                    pad_bbox_exact(p, n, 0..n.max(1))
                } else {
                    pad_bbox_exact(p, n, [side_layer])
                }
            }
        };
        if b.min.x <= b.max.x {
            r.include(b.min);
            r.include(b.max);
        }
    }
    if r.min.x > r.max.x {
        return None;
    }
    let centre = Point::new(mid(r.min.x, r.max.x), mid(r.min.y, r.max.y));
    Some(centre.rotated(c.position, turn))
}

/// Midpoint rounded half away from zero (model units).
fn mid(a: i64, b: i64) -> i64 {
    let s = a + b;
    if s >= 0 {
        (s + 1) / 2
    } else {
        -((-s + 1) / 2)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PnpOptions {
    /// Placement origin subtracted from every position; `None` = the board's user origin (`Board::origin`).
    pub origin: Option<Point>,
    /// Mirror X for bottom-side parts (as seen from the bottom). Off = top view for both sides.
    pub mirror_bottom_x: bool,
    /// Reported point (default: reference point).
    pub point: PlacePoint,
    /// With a pad-centre [`PlacePoint`]: report parts without pads at (0, 0) of the placement origin instead of their
    /// reference point (what RefEDA's own P&P does for pad-less parts – the model notes Round 11).
    pub padless_at_origin: bool,
    /// Also list parts whose component type is not in the BOM (Standard (No BOM), Net Tie (No BOM), Graphical) –
    /// RefEDA's P&P setting "Include Standard (No BOM) Items", off in the corpus OutJobs; its per-variant P&P leaves
    /// those parts out (main R20261102T2207, tr-ui tests/pnp_variants_reference.rs).
    pub include_no_bom: bool,
}

impl PnpOptions {
    /// The file that goes into ONE set with the Gerber and drill files of [`crate::fabrication_set`]: those count
    /// from the absolute origin, so the positions do too – else the parts of a board with an origin of its own land
    /// beside their pads.
    pub fn beside_gerber() -> PnpOptions {
        PnpOptions {
            origin: Some(Point::ORIGIN),
            ..Default::default()
        }
    }

    /// The placement file of an order package: beside its Gerber files, and each part at the centre of its pad
    /// centres, whatever its angle. The reference point of a connector often is its first pin. A part without pads
    /// stays at its reference point.
    pub fn order_package() -> PnpOptions {
        PnpOptions {
            point: PlacePoint::PartCentre,
            ..PnpOptions::beside_gerber()
        }
    }
}

/// Pick-and-place CSV: `Designator,Value,Footprint,Layer,X,Y,Rotation` (mm, degrees).
/// Fitted parts only (and only BOM component types unless `include_no_bom`), natural-sorted by designator.
pub fn pick_and_place_csv(board: &Board, variant: &Variant, opts: &PnpOptions) -> Vec<u8> {
    let mut comps: Vec<&Component> = board
        .components()
        .iter()
        .filter(|c| variant.fitted(c))
        .filter(|c| opts.include_no_bom || c.kind.in_bom())
        .collect();
    comps.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
    let origin = opts.origin.unwrap_or_else(|| board.origin());
    let mut s = String::with_capacity(64 * (comps.len() + 1));
    csv_row(
        &mut s,
        &[
            "Designator",
            "Value",
            "Footprint",
            "Layer",
            "X",
            "Y",
            "Rotation",
        ],
    );
    for c in comps {
        let at = match pad_center(board, c, opts.point) {
            Some(p) => p,
            None if opts.padless_at_origin && opts.point != PlacePoint::Reference => origin,
            None => c.position,
        };
        let mut x = nm(at.x - origin.x);
        let y = nm(at.y - origin.y);
        let bottom = c.side == Side::Bottom;
        if bottom && opts.mirror_bottom_x {
            x = -x;
        }
        let (xs, ys, rs) = (mm4(x), mm4(y), deg3(mdeg(c.rotation)));
        csv_row(
            &mut s,
            &[
                &c.designator,
                &c.comment,
                &c.footprint,
                if bottom { "Bottom" } else { "Top" },
                &xs,
                &ys,
                &rs,
            ],
        );
    }
    s.into_bytes()
}

/// One BOM line: parts sharing value + footprint + parameters + fitted state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomLine {
    pub value: String,
    pub footprint: String,
    pub params: Vec<(String, String)>,
    pub fitted: bool,
    pub designators: Vec<String>,
}

/// One BOM grouping column.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BomColumn {
    /// The component comment (RefEDA "Comment").
    Value,
    Footprint,
    /// A component parameter by name (missing = empty).
    Param(String),
}

/// BOM grouping and filtering. The default reproduces [`bom_lines`]: group by value + footprint + every parameter,
/// not-fitted parts listed as their own "No" lines, nothing excluded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BomOptions {
    /// Grouping columns (RefEDA OutJob BOM "grouped by", e.g. manufacturer part number + footprint); `None` = value +
    /// footprint + all parameters. A column outside the grouping keeps its value when every part of the line agrees,
    /// otherwise it lists the distinct values in designator order, joined with ", ".
    pub group_by: Option<Vec<BomColumn>>,
    /// Leave not-fitted parts out instead of listing them.
    pub omit_not_fitted: bool,
    /// Designators left out altogether (parts the design marks "no BOM" – tr-model has no such flag yet,
    /// MODEL_REQUESTS #28, so the caller supplies them).
    pub exclude: BTreeSet<String>,
}

/// Group components into BOM lines. Lines ordered fitted first, then by first designator (natural).
/// Value = the component comment (RefEDA "Comment"); parameters in name order (tr-model stores a sorted map).
pub fn bom_lines(board: &Board, variant: &Variant) -> Vec<BomLine> {
    bom_lines_with(board, variant, &BomOptions::default())
}

/// [`bom_lines`] with grouping columns and filters.
pub fn bom_lines_with(board: &Board, variant: &Variant, opts: &BomOptions) -> Vec<BomLine> {
    use std::collections::HashMap;
    let col = |c: &Component, k: &BomColumn| -> String {
        match k {
            BomColumn::Value => c.comment.clone(),
            BomColumn::Footprint => c.footprint.clone(),
            BomColumn::Param(n) => c.parameters.get(n).cloned().unwrap_or_default(),
        }
    };
    let mut comps: Vec<&Component> = board
        .components()
        .iter()
        .filter(|c| !opts.exclude.contains(&c.designator))
        // component types that are never in a BOM (Standard / Net Tie (No BOM), Graphical – main R20261102T2207)
        .filter(|c| c.kind.in_bom())
        .filter(|c| !opts.omit_not_fitted || variant.fitted(c))
        .collect();
    comps.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
    // group key: the grouping column values (or the full identity) + fitted
    let mut idx: HashMap<(Vec<String>, bool), usize> = HashMap::new();
    let mut groups: Vec<(bool, Vec<&Component>)> = Vec::new();
    for c in comps {
        let fitted = variant.fitted(c);
        let mut key: Vec<String> = match &opts.group_by {
            Some(cols) => cols.iter().map(|k| col(c, k)).collect(),
            None => vec![c.comment.clone(), c.footprint.clone()],
        };
        if opts.group_by.is_none() {
            for (k, v) in &c.parameters {
                key.push(k.clone());
                key.push(v.clone());
            }
        }
        let i = *idx.entry((key, fitted)).or_insert_with(|| {
            groups.push((fitted, Vec::new()));
            groups.len() - 1
        });
        groups[i].1.push(c);
    }
    let merge = |vals: Vec<String>| -> String {
        let mut d: Vec<String> = Vec::new();
        for v in vals {
            if !d.contains(&v) {
                d.push(v);
            }
        }
        d.join(", ")
    };
    let mut lines: Vec<BomLine> = groups
        .into_iter()
        .map(|(fitted, cs)| {
            let mut names: BTreeSet<&str> = BTreeSet::new();
            for c in &cs {
                names.extend(c.parameters.keys().map(|k| k.as_str()));
            }
            let params = names
                .into_iter()
                .map(|n| {
                    let vals = cs
                        .iter()
                        .map(|c| c.parameters.get(n).cloned().unwrap_or_default())
                        .collect();
                    (n.to_string(), merge(vals))
                })
                .collect();
            BomLine {
                value: merge(cs.iter().map(|c| c.comment.clone()).collect()),
                footprint: merge(cs.iter().map(|c| c.footprint.clone()).collect()),
                params,
                fitted,
                designators: cs.iter().map(|c| c.designator.clone()).collect(),
            }
        })
        .collect();
    lines.sort_by(|a, b| {
        b.fitted
            .cmp(&a.fitted)
            .then_with(|| natural_cmp(&a.designators[0], &b.designators[0]))
    });
    lines
}

/// Parameter column names of `lines`: union in first-seen order.
fn param_names(lines: &[BomLine]) -> Vec<&str> {
    let mut pnames: Vec<&str> = Vec::new();
    for l in lines {
        for (k, _) in &l.params {
            if !pnames.contains(&k.as_str()) {
                pnames.push(k);
            }
        }
    }
    pnames
}

/// BOM CSV: `Line,Quantity,Designators,Value,Footprint,<param names...>,Fitted`.
/// Parameter columns = union of parameter names in first-seen order.
pub fn bom_csv(board: &Board, variant: &Variant) -> Vec<u8> {
    bom_csv_with(board, variant, &BomOptions::default())
}

/// [`bom_csv`] with grouping columns and filters ([`BomOptions`]).
pub fn bom_csv_with(board: &Board, variant: &Variant, opts: &BomOptions) -> Vec<u8> {
    let lines = bom_lines_with(board, variant, opts);
    let pnames = param_names(&lines);
    let mut s = String::new();
    let mut hdr = vec!["Line", "Quantity", "Designators", "Value", "Footprint"];
    hdr.extend(pnames.iter().copied());
    hdr.push("Fitted");
    csv_row(&mut s, &hdr);
    for (n, l) in lines.iter().enumerate() {
        let line_no = (n + 1).to_string();
        let qty = l.designators.len().to_string();
        let des = l.designators.join(", ");
        let mut row: Vec<&str> = vec![&line_no, &qty, &des, &l.value, &l.footprint];
        for p in &pnames {
            row.push(
                l.params
                    .iter()
                    .find(|(k, _)| k == p)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or(""),
            );
        }
        row.push(if l.fitted { "Yes" } else { "No" });
        csv_row(&mut s, &row);
    }
    s.into_bytes()
}

/// BOM as an Excel workbook (sheet "BOM", same columns as [`bom_csv`], Quantity numeric, bold frozen header,
/// auto-fitted columns). Errors are the writer's messages.
#[cfg(feature = "xlsx")]
pub fn bom_xlsx(board: &Board, variant: &Variant) -> Result<Vec<u8>, String> {
    bom_xlsx_with(board, variant, &BomOptions::default())
}

/// [`bom_xlsx`] with grouping columns and filters ([`BomOptions`]).
#[cfg(feature = "xlsx")]
pub fn bom_xlsx_with(
    board: &Board,
    variant: &Variant,
    opts: &BomOptions,
) -> Result<Vec<u8>, String> {
    use rust_xlsxwriter::{DocProperties, ExcelDateTime, Format, Workbook};
    let e = |x: rust_xlsxwriter::XlsxError| x.to_string();
    let lines = bom_lines_with(board, variant, opts);
    let pnames = param_names(&lines);
    let mut wb = Workbook::new();
    // Fixed creation date: the BOM must be byte-reproducible (the library would stamp the current time).
    let t0 = ExcelDateTime::from_ymd(2000, 1, 1).map_err(e)?;
    wb.set_properties(&DocProperties::new().set_creation_datetime(&t0));
    let bold = Format::new().set_bold();
    let ws = wb.add_worksheet();
    ws.set_name("BOM").map_err(e)?;
    let mut hdr = vec!["Line", "Quantity", "Designators", "Value", "Footprint"];
    hdr.extend(pnames.iter().copied());
    hdr.push("Fitted");
    for (c, h) in hdr.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, *h, &bold)
            .map_err(e)?;
    }
    for (i, l) in lines.iter().enumerate() {
        let r = i as u32 + 1;
        ws.write_number(r, 0, (i + 1) as f64).map_err(e)?;
        ws.write_number(r, 1, l.designators.len() as f64)
            .map_err(e)?;
        ws.write_string(r, 2, l.designators.join(", ")).map_err(e)?;
        ws.write_string(r, 3, &l.value).map_err(e)?;
        ws.write_string(r, 4, &l.footprint).map_err(e)?;
        for (k, p) in pnames.iter().enumerate() {
            if let Some((_, v)) = l.params.iter().find(|(n, _)| n == p) {
                ws.write_string(r, 5 + k as u16, v).map_err(e)?;
            }
        }
        ws.write_string(
            r,
            5 + pnames.len() as u16,
            if l.fitted { "Yes" } else { "No" },
        )
        .map_err(e)?;
    }
    ws.set_freeze_panes(1, 0).map_err(e)?;
    ws.autofit();
    wb.save_to_buffer().map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{mm, BoardBuilder};

    #[test]
    fn part_name_prefers_library_reference() {
        let mut b = BoardBuilder::new(2, mm(1.6));
        let c = b.add_component("U1", "SOT23", Point::mm(1.0, 1.0), 0.0, Side::Top);
        b.component_mut(c).unwrap().comment = "LDO 3V3".into();
        let board = b.build();
        let mut comp = board.components().iter().next().unwrap().clone();
        assert_eq!(part_name(&comp), "LDO 3V3");
        comp.parameters.insert("LibReference".into(), "  ".into());
        assert_eq!(part_name(&comp), "LDO 3V3", "blank reference ignored");
        comp.parameters
            .insert("LibReference".into(), "SAMPLE-LDO-3V3".into());
        assert_eq!(part_name(&comp), "SAMPLE-LDO-3V3");
    }

    fn comp(b: &mut BoardBuilder, r: &str, v: &str, side: Side, x: f64, y: f64, rot: f64) {
        let id = b.add_component(r, "R0603", Point::mm(x, y), rot, side);
        b.component_mut(id).unwrap().comment = v.into();
    }

    fn dnp(list: &[&str]) -> Variant {
        Variant {
            not_fitted: list.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["R10", "R2", "C1", "R1", "U1A", "R02", "R10A", "r3"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["C1", "R1", "R02", "R2", "r3", "R10", "R10A", "U1A"]);
    }

    #[test]
    fn number_formatting() {
        assert_eq!(mm4(0), "0.0000");
        assert_eq!(mm4(1_234_567), "1.2346");
        assert_eq!(mm4(-1_234_549), "-1.2345");
        assert_eq!(mm4(-40), "0.0000");
        assert_eq!(deg3(-90_000), "270.000");
        assert_eq!(deg3(360_000), "0.000");
        assert_eq!(deg3(45_500), "45.500");
    }

    #[test]
    fn csv_quoting() {
        let mut s = String::new();
        csv_row(&mut s, &["a", "b,c", "say \"hi\"", "x\ny"]);
        assert_eq!(s, "a,\"b,c\",\"say \"\"hi\"\"\",\"x\ny\"\r\n");
    }

    #[test]
    fn pnp_exact() {
        let mut b = Board::builder(2, mm(1.6));
        comp(&mut b, "R10", "10k", Side::Top, 12.5, 3.0, 90.0);
        comp(&mut b, "R2", "1k, 1%", Side::Bottom, 1.0, 2.0, -45.0);
        comp(&mut b, "R3", "1k", Side::Top, 0.0, 0.0, 0.0);
        let board = b.build();
        let v = dnp(&["R3"]);
        let out =
            String::from_utf8(pick_and_place_csv(&board, &v, &PnpOptions::default())).unwrap();
        assert_eq!(
            out,
            "Designator,Value,Footprint,Layer,X,Y,Rotation\r\n\
             R2,\"1k, 1%\",R0603,Bottom,1.0000,2.0000,315.000\r\n\
             R10,10k,R0603,Top,12.5000,3.0000,90.000\r\n"
        );
        let m = PnpOptions {
            origin: Some(Point::mm(0.5, 0.0)),
            mirror_bottom_x: true,
            ..Default::default()
        };
        let out = String::from_utf8(pick_and_place_csv(&board, &v, &m)).unwrap();
        assert!(out.contains("R2,\"1k, 1%\",R0603,Bottom,-0.5000,2.0000,315.000\r\n"));
        // Board user origin is the default placement origin.
        let mut bb = BoardBuilder::from_board(board);
        bb.origin(Point::mm(1.0, 1.0));
        let out =
            String::from_utf8(pick_and_place_csv(&bb.build(), &v, &PnpOptions::default())).unwrap();
        assert!(out.contains("R10,10k,R0603,Top,11.5000,2.0000,90.000\r\n"));
    }

    #[test]
    fn pnp_pad_center() {
        use tr_model::{PadShape, PadShapeKind};
        let mut b = Board::builder(2, mm(1.6));
        let c = b.add_component("U1", "SOT", Point::mm(10.0, 10.0), 0.0, Side::Top);
        let sh = |x: f64, y: f64| PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mm(x),
            size_y: mm(y),
            offset: Point::ORIGIN,
        };
        // pads at x 10 (1 × 1) and 13 (2 × 1): union x 9.5 … 14, y 9.5 … 10.5 → centre (11.75, 10)
        b.add_smd_pad(
            Some(c),
            "1",
            Point::mm(10.0, 10.0),
            tr_model::Layer::Copper(0),
            sh(1.0, 1.0),
            None,
        );
        b.add_smd_pad(
            Some(c),
            "2",
            Point::mm(13.0, 10.0),
            tr_model::Layer::Copper(0),
            sh(2.0, 1.0),
            None,
        );
        b.add_component("MH", "HOLE", Point::mm(1.0, 2.0), 0.0, Side::Top);
        let board = b.build();
        let o = PnpOptions {
            point: PlacePoint::PadCenter,
            ..Default::default()
        };
        let out = String::from_utf8(pick_and_place_csv(&board, &Variant::default(), &o)).unwrap();
        assert!(
            out.contains("U1,,SOT,Top,11.7500,10.0000,0.000\r\n"),
            "{out}"
        );
        assert!(
            out.contains("MH,,HOLE,Top,1.0000,2.0000,0.000\r\n"),
            "{out}"
        );
        assert_eq!(mid(-3, 0), -2);
        assert_eq!(mid(3, 0), 2);
    }

    #[test]
    fn bom_grouping() {
        let mut b = Board::builder(2, mm(1.6));
        comp(&mut b, "R10", "10k", Side::Top, 0.0, 0.0, 0.0);
        comp(&mut b, "R2", "10k", Side::Bottom, 0.0, 0.0, 0.0);
        comp(&mut b, "R3", "1k", Side::Top, 0.0, 0.0, 0.0);
        comp(&mut b, "R1", "10k", Side::Top, 0.0, 0.0, 0.0);
        let r3 = b.board().component_by_designator("R3").unwrap().id;
        b.component_mut(r3)
            .unwrap()
            .parameters
            .insert("MPN".into(), "X-1K".into());
        let board = b.build();
        let out = String::from_utf8(bom_csv(&board, &dnp(&["R1"]))).unwrap();
        assert_eq!(
            out,
            "Line,Quantity,Designators,Value,Footprint,MPN,Fitted\r\n\
             1,2,\"R2, R10\",10k,R0603,,Yes\r\n\
             2,1,R3,1k,R0603,X-1K,Yes\r\n\
             3,1,R1,10k,R0603,,No\r\n"
        );
    }

    /// The .xlsx is a valid OOXML zip whose sheet holds the same cells as the CSV (checked with Python's
    /// standard-library zip + XML reader as an independent black box; skipped without a working Python 3).
    #[cfg(feature = "xlsx")]
    #[test]
    fn bom_xlsx_matches_csv() {
        let (b, v) = crate::synth::synth_board_variant(9, 4, 2000);
        let x = bom_xlsx(&b, &v).unwrap();
        assert_eq!(&x[..2], b"PK");
        let dir = std::env::temp_dir().join(format!("tr_out_bom_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bom.xlsx");
        std::fs::write(&path, &x).unwrap();
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/xlsx_cells.py");
        // desktop runs 48253562674 / 48293262288 (Windows): `python3` there is the Microsoft Store alias stub, which
        // starts, prints "Python was not found" and exits non-zero – so the interpreter is probed first (python3, then
        // the Windows launcher `py -3`, then python) and the first one that really runs Python 3 is used
        let python = [
            ("python3", &[][..]),
            ("py", &["-3"][..]),
            ("python", &[][..]),
        ]
        .into_iter()
        .find(|(exe, pre)| {
            std::process::Command::new(exe)
                .args(*pre)
                .args([
                    "-I",
                    "-c",
                    "import sys, zipfile; sys.exit(sys.version_info[0] != 3)",
                ])
                .output()
                .is_ok_and(|o| o.status.success())
        });
        let Some((exe, pre)) = python else {
            eprintln!("skipped: no working Python 3 (python3 / py -3 / python)");
            return;
        };
        let o = std::process::Command::new(exe)
            .args(pre)
            .arg("-I")
            .arg(script)
            .arg(&path)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let csv = String::from_utf8(bom_csv(&b, &v)).unwrap();
        let mut want = String::new();
        for line in csv.split("\r\n").filter(|l| !l.is_empty()) {
            // CSV fields here never contain quotes except designator lists ("R1, R2").
            let mut f = Vec::new();
            let mut cur = String::new();
            let mut q = false;
            for ch in line.chars() {
                match ch {
                    '"' => q = !q,
                    ',' if !q => f.push(std::mem::take(&mut cur)),
                    c => cur.push(c),
                }
            }
            f.push(cur);
            want.push_str(&f.join("\t"));
            want.push('\n');
        }
        assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn synth_assembly_consistent() {
        let (b, v) = crate::synth::synth_board_variant(7, 4, 4000);
        assert!(!b.components().is_empty());
        assert!(!v.not_fitted.is_empty());
        let pnp = String::from_utf8(pick_and_place_csv(&b, &v, &PnpOptions::default())).unwrap();
        let fitted = b.components().iter().filter(|c| v.fitted(c)).count();
        assert_eq!(pnp.lines().count(), fitted + 1);
        let total: usize = bom_lines(&b, &v).iter().map(|l| l.designators.len()).sum();
        assert_eq!(total, b.components().len());
        // Every component pad belongs to an existing component.
        for p in b.pads().iter() {
            if let Some(c) = p.component {
                assert!(b.component(c).is_some());
            }
        }
    }
}
