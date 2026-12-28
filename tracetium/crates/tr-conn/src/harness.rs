//! The nets a signal harness of a sheet carries (QUEUE Q-303) – for the rules of a directive placed on the harness.
//!
//! The harness objects are in the file's second record list ([`Sheet::additional`]). A signal harness line (record
//! 218) meets a harness connector (record 215) at the connector's primary connection point; the connector's entries
//! (record 216) sit on its opposite edge, a wire that touches an entry is a net of the harness. Geometry as drawn by
//! the renderer (`tr-render`, module `harness`).
//!
//! Harnesses are NOT part of the netlist yet: this module looks at one sheet, never joins nets and never follows a
//! harness to another sheet.
//!
//! Licence: MIT OR Apache-2.0.

use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

const CONNECTOR: SchKind = SchKind::Other(215);
const ENTRY: SchKind = SchKind::Other(216);
const SIGNAL_HARNESS: SchKind = SchKind::Other(218);

/// What a point on a signal harness stands for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HarnessAt {
    /// Name and connection point of the entries of every connector on the harness, in the order their rules get:
    /// names descending, digits by value, case ignored (measured, Q-303).
    pub entries: Vec<(String, Point)>,
    /// An entry carries a harness itself.
    pub nested: bool,
    /// A line ends at no connector of this sheet, or an entry was left out: the harness may have more nets than the
    /// entries here say.
    pub open_end: bool,
    /// Connectors of the sheet and entries of this harness left out: a damaged size or place puts their connection
    /// point outside the coordinate range.
    pub out_of_range: usize,
}

/// What [`HarnessAt::out_of_range`] says of the sheet `doc`.
pub(crate) fn left_out(doc: &str, n: usize) -> String {
    format!("{doc}: {n} harness connector(s) or entries")
}

/// Primary connection point of a connector; `None`: a damaged size or place puts it outside the coordinate range.
fn primary(c: &SchObject) -> Option<Point> {
    let (w, h) = size(c);
    let t = tens(c, "PrimaryConnectionPosition", 10);
    let (x, y) = (c.location.x, c.location.y);
    Some(match side(c) {
        0 => Point::new(x, y.checked_sub(t)?),
        2 => Point::new(x.checked_add(t)?, y),
        3 => Point::new(x.checked_add(t)?, y.checked_sub(h)?),
        _ => Point::new(x.checked_add(w)?, y.checked_sub(t)?),
    })
}

/// Connection point of entry `e` of connector `c`; `None` as for [`primary`].
fn entry(c: &SchObject, e: &SchObject) -> Option<Point> {
    let (w, h) = size(c);
    let t = mil(
        e.props.get_i64("DistanceFromTop").unwrap_or(0) as f64 * 100.0
            + e.props.get_i64("DistanceFromTop_Frac1").unwrap_or(0) as f64 / 10_000.0,
    );
    let (x, y) = (c.location.x, c.location.y);
    Some(match side(c) {
        0 => Point::new(x.checked_add(w)?, y.checked_sub(t)?),
        2 => Point::new(x.checked_add(t)?, y.checked_sub(h)?),
        3 => Point::new(x.checked_add(t)?, y),
        _ => Point::new(x, y.checked_sub(t)?),
    })
}

/// The connection points of the harness entries of `sheet`; an entry with a damaged size or place is left out.
pub fn harness_entry_points(sheet: &Sheet) -> Vec<Point> {
    let live = |k: SchKind| {
        let all = sheet.additional.iter();
        all.filter(move |o| !o.deleted && o.kind == k)
    };
    // `owner` indexes the second list
    let of = |e: &SchObject| live(CONNECTOR).find(|c| e.owner == Some(c.id));
    live(ENTRY).filter_map(|e| entry(of(e)?, e)).collect()
}

/// 0 = bracket left, 1 (default) = right, 2 = top, 3 = bottom; the entries are on the opposite edge.
fn side(c: &SchObject) -> i64 {
    c.props.get_i64("HarnessConnectorSide").unwrap_or(1)
}

/// A property in 10-mil units.
fn tens(o: &SchObject, key: &str, default: i64) -> i64 {
    mil(o.props.get_i64(key).unwrap_or(default) as f64 * 10.0)
}

fn size(c: &SchObject) -> (i64, i64) {
    (tens(c, "XSize", 0).max(0), tens(c, "YSize", 0).max(0))
}

/// The signal harness at `p` (`None`: no harness line there): lines that touch end to line, and connectors they reach
/// with their primary connection point, belong together.
pub(crate) fn at(
    sheet: &Sheet,
    p: Point,
    on: &dyn Fn(&SchObject, Point) -> bool,
) -> Option<HarnessAt> {
    let live = |k: SchKind| {
        sheet
            .additional
            .iter()
            .filter(move |o| !o.deleted && o.kind == k)
    };
    let lines: Vec<&SchObject> = live(SIGNAL_HARNESS)
        .filter(|o| o.points.len() >= 2)
        .collect();
    let ends = |o: &SchObject| -> Vec<Point> {
        o.points
            .first()
            .into_iter()
            .chain(o.points.last())
            .copied()
            .collect()
    };
    let mut mine: Vec<bool> = lines.iter().map(|l| on(l, p)).collect();
    if !mine.contains(&true) {
        return None;
    }
    loop {
        let next: Vec<bool> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                mine[i]
                    || lines.iter().zip(&mine).any(|(m, in_run)| {
                        *in_run
                            && (ends(l).iter().any(|e| on(m, *e))
                                || ends(m).iter().any(|e| on(l, *e)))
                    })
            })
            .collect();
        if next == mine {
            break;
        }
        mine = next;
    }
    let run: Vec<&SchObject> = lines
        .iter()
        .zip(&mine)
        .filter(|(_, m)| **m)
        .map(|(l, _)| *l)
        .collect();
    let mut out = HarnessAt::default();
    let mut connectors: Vec<(&SchObject, Point)> = Vec::new();
    for c in live(CONNECTOR) {
        match primary(c) {
            Some(at) if run.iter().any(|l| on(l, at)) => connectors.push((c, at)),
            Some(_) => {}
            None => out.out_of_range += 1,
        }
    }
    let mut lost_entry = false;
    for e in live(ENTRY) {
        // `owner` indexes the second list
        let Some((c, _)) = connectors
            .iter()
            .find(|(c, _)| e.owner.is_some_and(|w: SchId| w == c.id))
        else {
            continue;
        };
        let Some(at) = entry(c, e) else {
            out.out_of_range += 1;
            lost_entry = true;
            continue;
        };
        out.nested |= lines.iter().any(|l| on(l, at));
        out.entries.push((e.name.to_lowercase(), at));
    }
    out.entries.sort_by(|a, b| crate::natural(&b.0, &a.0));
    // an end is closed when a connector or another line of the run is there
    out.open_end = lost_entry
        || run.iter().enumerate().any(|(i, l)| {
            ends(l).iter().any(|e| {
                !connectors.iter().any(|(_, at)| at == e)
                    && !run.iter().enumerate().any(|(j, m)| j != i && on(m, *e))
            })
        });
    Some(out)
}
