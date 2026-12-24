//! Pick-and-place report in the reference tool's own layout (R4 OutJob output settings, main runner R20261103T0608):
//! a header block (title, file path, date, time, VCS revision, variant, units) followed by one CSV table whose columns,
//! units and decimal separator come from the OutJob's P&P setup (`Record=PickPlaceView`, decoded by tr-io-refeda).
//!
//! Oracle: the reference tool's own P&P files in the corpus outputs (two boards): header lines 5–12, the column line
//! and the row order (board component order) are equal; `Center-X/Y` = the centre of the box around the pads' centre
//! points ([`PlacePoint::PadCentres`], as in the Pick and Place command) snapped to the reference's internal unit (1/10000 mil, half away from zero), parts without pads at the placement origin.
//! UNPROVEN (no reference file): imperial units (written as mil with 4 decimals), `ShowUnits=False`, the text format
//! (not written – the caller reports it), the columns Footprint Description and Variation.
use crate::assembly::{pad_center, PlacePoint, Variant};
use tr_model::units::{Coord, UNITS_PER_MIL};
use tr_model::{Board, Component, Point, Side};

/// Header block fields (the caller knows the path, the clock and the project's VCS state).
#[derive(Clone, Debug, Default)]
pub struct PnpHeader {
    /// First line (the reference writes its product name here).
    pub title: String,
    /// Full path of the written file.
    pub path: String,
    /// `dd.mm.yy`.
    pub date: String,
    /// `HH:MM`.
    pub time: String,
    /// VCS revision of the project, empty = "Not in VersionControl".
    pub revision: String,
    /// Variant name, empty = "No variations".
    pub variant: String,
}

/// One output column: the reference column name (`Designator`, `Center-X`, … or a component parameter name when
/// `fixed` is false) and whether it is a length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PnpReportColumn {
    pub name: String,
    pub fixed: bool,
    pub metric: bool,
}

/// Report format (from the OutJob P&P setup).
#[derive(Clone, Debug)]
pub struct PnpReportFormat {
    pub metric: bool,
    pub show_units: bool,
    /// Decimal separator of length values ("." or ",").
    pub separator: String,
    pub include_no_bom: bool,
    /// "Y-Flip Bottom Side Components": Ref-Y and Pad-Y of a part on the bottom change their sign, Center-Y does not
    /// (measured).
    pub y_flip: bool,
    /// Visible columns in output order.
    pub columns: Vec<PnpReportColumn>,
    /// Placement origin (`None` = the board's user origin).
    pub origin: Option<Point>,
}

impl Default for PnpReportFormat {
    fn default() -> Self {
        let c = |n: &str, m: bool| PnpReportColumn {
            name: n.into(),
            fixed: true,
            metric: m,
        };
        PnpReportFormat {
            metric: true,
            show_units: true,
            separator: ".".into(),
            include_no_bom: false,
            y_flip: false,
            columns: vec![
                c("Designator", false),
                c("Center-X", true),
                c("Center-Y", true),
                c("Layer", false),
                c("Rotation", false),
            ],
            origin: None,
        }
    }
}

/// 1/10000 mil in model units – the reference's internal unit; P&P coordinates are snapped to it.
const REF_UNIT: Coord = UNITS_PER_MIL / 10_000;

fn snap(v: Coord) -> Coord {
    let q = (v.abs() + REF_UNIT / 2) / REF_UNIT;
    v.signum() * q * REF_UNIT
}

/// Length text with 4 decimals (mm, or mil when not metric), rounding half away from zero, optional unit suffix.
fn length(v: Coord, f: &PnpReportFormat) -> String {
    let per = if f.metric {
        tr_model::units::UNITS_PER_MM
    } else {
        UNITS_PER_MIL
    };
    let step = per / 10_000; // one unit of the 4th decimal
    let q = (v.abs() as i128 * 2 + step as i128) / (2 * step as i128);
    let sign = if v < 0 && q != 0 { "-" } else { "" };
    let s = format!("{sign}{}{}{:04}", q / 10_000, f.separator, q % 10_000);
    if f.show_units {
        format!("{s}{}", if f.metric { "mm" } else { "mil" })
    } else {
        s
    }
}

fn kind_name(c: &Component) -> &'static str {
    use tr_model::ComponentKind as K;
    match c.kind {
        K::Standard => "Standard",
        K::Mechanical => "Mechanical",
        K::Graphical => "Graphical",
        K::NetTie => "Net Tie (In BOM)",
        K::NetTieNoBom => "Net Tie",
        K::StandardNoBom => "Standard (No BOM)",
        K::Jumper => "Jumper",
    }
}

/// The pad the columns Pad-X/Y tell, measured on 76 parts of three boards: one named exactly `1`, `A` or `A1` (no
/// priority among the three), of several the last in the board file; without any the first pad of the part in the
/// file. The board keeps the order of the file.
fn reported_pad(board: &Board, c: &Component) -> Option<Point> {
    let mut first = None;
    let mut named = None;
    for p in board.pads_of(c.id) {
        first.get_or_insert(p.position);
        if matches!(p.name.as_str(), "1" | "A" | "A1") {
            named = Some(p.position);
        }
    }
    // the position of a pad is the centre of its hole, also under copper that stands beside it
    named.or(first)
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    out.push_str(&s.replace('"', "\"\""));
    out.push('"');
}

/// The rows' components: fitted, BOM component types unless `include_no_bom`, in board (file) order – the reference
/// keeps the board's component order (both corpus boards).
pub fn report_components<'a>(
    board: &'a Board,
    variant: &Variant,
    f: &PnpReportFormat,
) -> Vec<&'a Component> {
    board
        .components()
        .iter()
        .filter(|c| variant.fitted(c))
        .filter(|c| f.include_no_bom || c.kind.in_bom())
        .collect()
}

/// The P&P report (CR LF lines).
pub fn pick_and_place_report_csv(
    board: &Board,
    variant: &Variant,
    f: &PnpReportFormat,
    h: &PnpHeader,
) -> Vec<u8> {
    let origin = f.origin.unwrap_or_else(|| board.origin());
    let unit = if f.metric { "mm" } else { "mil" };
    let mut s = String::new();
    let rev = if h.revision.is_empty() {
        "Not in VersionControl"
    } else {
        h.revision.as_str()
    };
    let var = if h.variant.is_empty() {
        "No variations"
    } else {
        h.variant.as_str()
    };
    for l in [
        h.title.as_str(),
        h.path.as_str(),
        "",
        &"=".repeat(120),
        "File Design Information:",
        "",
        &format!("Date:       {}", h.date),
        &format!("Time:       {}", h.time),
        &format!("Revision:   {rev}"),
        &format!("Variant:    {var}"),
        &format!("Units used: {unit}"),
        "",
    ] {
        s.push_str(l);
        s.push_str("\r\n");
    }
    for (i, c) in f.columns.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        if c.metric {
            quote(&mut s, &format!("{}({unit})", c.name));
        } else {
            quote(&mut s, &c.name);
        }
    }
    s.push_str("\r\n");
    for c in report_components(board, variant, f) {
        let center = pad_center(board, c, PlacePoint::PadCentres).unwrap_or(origin);
        let rel = |p: Point| (snap(p.x - origin.x), snap(p.y - origin.y));
        let (cx, cy) = rel(center);
        let (rx, ry) = rel(c.position);
        // a part without pads: 0 / 0, like its centre
        let (px, py) = rel(reported_pad(board, c).unwrap_or(origin));
        let flipped = f.y_flip && c.side == Side::Bottom;
        let (ry, py) = if flipped { (-ry, -py) } else { (ry, py) };
        for (i, col) in f.columns.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let v: String = if !col.fixed {
                c.parameters.get(&col.name).cloned().unwrap_or_default()
            } else {
                match col.name.as_str() {
                    "Designator" => c.designator.clone(),
                    "Comment" => c.comment.clone(),
                    "Layer" => match c.side {
                        Side::Bottom => "BottomLayer".into(),
                        _ => "TopLayer".into(),
                    },
                    // measured: only this name gets underscores for its spaces
                    "Footprint" => c.footprint.replace(' ', "_"),
                    "Footprint Description" => c
                        .parameters
                        .get("FootprintDescription")
                        .cloned()
                        .unwrap_or_default(),
                    "Description" => c.parameters.get("Description").cloned().unwrap_or_default(),
                    "Center-X" => length(cx, f),
                    "Center-Y" => length(cy, f),
                    "Ref-X" => length(rx, f),
                    "Ref-Y" => length(ry, f),
                    "Pad-X" => length(px, f),
                    "Pad-Y" => length(py, f),
                    "Height" => length(c.height, f),
                    "Rotation" => format!("{}", (c.rotation.round() as i64).rem_euclid(360)),
                    "ComponentKind" => kind_name(c).into(),
                    _ => String::new(),
                }
            };
            quote(&mut s, &v);
        }
        s.push_str("\r\n");
    }
    s.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_round_half_away_and_use_the_separator() {
        let f = PnpReportFormat::default();
        let mm = tr_model::units::UNITS_PER_MM;
        assert_eq!(length(mm * 64 + mm / 2, &f), "64.5000mm");
        assert_eq!(length(-(mm / 20_000), &f), "-0.0001mm");
        assert_eq!(length(-(mm / 30_000), &f), "0.0000mm");
        let g = PnpReportFormat {
            separator: ",".into(),
            show_units: false,
            ..Default::default()
        };
        assert_eq!(length(mm * 3 / 2, &g), "1,5000");
        let i = PnpReportFormat {
            metric: false,
            ..Default::default()
        };
        assert_eq!(length(UNITS_PER_MIL * 100, &i), "100.0000mil");
        assert_eq!(snap(REF_UNIT / 2), REF_UNIT);
        assert_eq!(snap(-REF_UNIT / 2), -REF_UNIT);
    }
}
