//! Report of the test points of the bare board (fabrication) or of the fitted one (assembly): the pads and vias that
//! carry the test point flag of a side, one row per side, as CSV and as text.
//!
//! Measured against reports RefEDA 26.10 wrote (`tests/it/test_points_measured.rs`): the columns, the names, the
//! numbers, the widths of the text and the groups (top before bottom; undrilled lands, drilled lands, vias). The rows of
//! a group stand in the order of the board; RefEDA's own order inside a group is not known.

use tr_model::units::{UNITS_PER_MIL, UNITS_PER_MM};
use tr_model::{Board, Coord, Point, PrimFlags};

/// The test points that are told: of which sides, and for which test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestSides {
    pub top: bool,
    pub bottom: bool,
    /// Those for the test of the fitted board, not of the bare one.
    pub assembly: bool,
}

impl TestSides {
    /// Both sides, for the test of the bare board.
    pub const BOTH: TestSides = TestSides {
        top: true,
        bottom: true,
        assembly: false,
    };

    /// The told sides (top, bottom) an object is a test point from.
    pub(crate) fn of(self, f: &PrimFlags) -> (bool, bool) {
        let (top, bottom) = if self.assembly {
            (f.test.assembly_top, f.test.assembly_bottom)
        } else {
            (f.test.top, f.test.bottom)
        };
        (self.top && top, self.bottom && bottom)
    }
}

const COLUMNS: [&str; 7] = [
    "Net",
    "Name",
    "X Coord",
    "Y Coord",
    "Side",
    "Hole Size",
    "Type",
];

/// The report of one board.
pub struct TestPointReport {
    rows: Vec<[String; 7]>,
}

/// A length with at most four decimals in mm or three in mil and its unit, half away from zero.
fn length(v: Coord, metric: bool) -> String {
    let (per, unit, decimals) = if metric {
        (i128::from(UNITS_PER_MM), "mm", 4)
    } else {
        (i128::from(UNITS_PER_MIL), "mil", 3)
    };
    let one = 10i128.pow(decimals);
    let q = (i128::from(v).abs() * 2 * one + per) / (2 * per);
    let sign = if v < 0 && q != 0 { "-" } else { "" };
    let text = format!("{}.{:0w$}", q / one, q % one, w = decimals as usize);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{sign}{text}{unit}")
}

impl TestPointReport {
    /// The test points of `sides`, positions counted from `origin`.
    pub fn new(board: &Board, origin: Point, metric: bool, sides: TestSides) -> TestPointReport {
        let mut rows = Vec::new();
        let mut add = |net, name: &str, at: Point, hole, kind: &str, group: u8, f: &PrimFlags| {
            let (top, bottom) = sides.of(f);
            for (side, on) in [("Top", top), ("Bottom", bottom)] {
                if on {
                    let row = [
                        board.net_name(net).unwrap_or_default().to_string(),
                        name.to_string(),
                        length(at.x.saturating_sub(origin.x), metric),
                        length(at.y.saturating_sub(origin.y), metric),
                        side.to_string(),
                        length(hole, metric),
                        kind.to_string(),
                    ];
                    rows.push(((side == "Bottom", group), row));
                }
            }
        };
        for p in board.pads().iter() {
            let part = p.component.and_then(|c| board.component(c));
            let part = part.map_or("Free", |c| c.designator.as_str());
            let name = format!("{part}-{}", p.name);
            match &p.hole {
                Some(h) => add(
                    p.net,
                    &name,
                    p.position,
                    h.diameter,
                    "Through hole",
                    1,
                    &p.flags,
                ),
                None => add(p.net, &name, p.position, 0, "Surface mount", 0, &p.flags),
            }
        }
        for v in board.vias().iter() {
            use crate::excellon::Span;
            let kind = match crate::excellon::via_span(v, board.copper_count()) {
                None => continue, // wholly outside the stack: not a feature of this board
                Some((Span::Pth | Span::Npth, _)) => "Through hole",
                Some((Span::Blind(..) | Span::Buried(..), _)) => "Blind/buried",
            };
            add(v.net, "Via", v.position, v.hole, kind, 2, &v.flags);
        }
        rows.sort_by_key(|(group, _)| *group);
        TestPointReport {
            rows: rows.into_iter().map(|(_, row)| row).collect(),
        }
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// CSV with every value in quotes; a quote inside a value is doubled.
    pub fn csv(&self) -> Vec<u8> {
        let line = |cells: &[String]| {
            let quoted = cells
                .iter()
                .map(|c| format!("\"{}\"", c.replace('"', "\"\"")));
            quoted.collect::<Vec<_>>().join(",") + "\r\n"
        };
        let mut out = line(&COLUMNS.map(String::from));
        for row in &self.rows {
            out.push_str(&line(row));
        }
        out.into_bytes()
    }

    /// Text in columns of twelve characters; a longer value moves the rest of its line, as in RefEDA's report.
    pub fn text(&self) -> Vec<u8> {
        let mut out = String::new();
        for c in COLUMNS {
            out.push_str(&format!("{c:<12}"));
        }
        for [net, name, x, y, side, hole, kind] in &self.rows {
            out.push_str(&format!(
                "\r\n{net:<12}{name:<12}{x:>10}  {y:>10}  {side:<12}{hole:>10}  {kind}"
            ));
        }
        out.push_str("\r\n");
        out.into_bytes()
    }
}
