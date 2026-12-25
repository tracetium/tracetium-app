//! The connection dots of buses and signal harnesses on a schematic sheet. The reference tool draws them by the same
//! rule as the dots of wires, but stores no record for them (measured in 26.10.1): a sheet file holds junction records
//! on wires only. A KiCad sheet holds every dot as a record, so nothing is worked out for it.
//!
//! Licence: MIT OR Apache-2.0.
use crate::sch::{SchKind, SchObject, Sheet};
use crate::units::Point;
use std::collections::BTreeSet;

/// Record number of a signal harness (`Sheet::additional`).
const SIGNAL_HARNESS: u32 = 218;

impl Sheet {
    /// Does the file of this sheet hold the dots of its buses as records?
    pub fn stores_bus_dots(&self) -> bool {
        self.file_name.to_ascii_lowercase().ends_with(".kicad_sch")
    }
}

/// Does `p` lie on the segment, but not at one of its ends?
pub fn strictly_inside(p: Point, a: Point, b: Point) -> bool {
    if p == a || p == b {
        return false;
    }
    let cross =
        (b.x - a.x) as i128 * (p.y - a.y) as i128 - (b.y - a.y) as i128 * (p.x - a.x) as i128;
    cross == 0
        && p.x >= a.x.min(b.x)
        && p.x <= a.x.max(b.x)
        && p.y >= a.y.min(b.y)
        && p.y <= a.y.max(b.y)
}

/// The connections at `p`: a segment of `lines` that ends there counts 1, one that passes through counts 2. Also
/// whether one ends there.
pub fn meeting<'a>(lines: impl Iterator<Item = &'a SchObject>, p: Point) -> (usize, bool) {
    let (mut n, mut ends) = (0, false);
    for w in lines.flat_map(|o| o.points.windows(2)) {
        if w[0] == p || w[1] == p {
            n += 1;
            ends = true;
        } else if strictly_inside(p, w[0], w[1]) {
            n += 2;
        }
    }
    (n, ends)
}

/// The dots of the buses and signal harnesses that `sheet` has no record for, each with a line it is on. A bus and a
/// harness that meet get one, too; a wire on either gets none.
pub fn line_dots(sheet: &Sheet) -> Vec<(Point, &SchObject)> {
    if sheet.stores_bus_dots() {
        return Vec::new();
    }
    let buses = sheet.of_kind(SchKind::Bus);
    let extra = sheet.additional.iter().filter(|o| !o.deleted);
    let harnesses = extra.filter(|o| o.kind == SchKind::Other(SIGNAL_HARNESS));
    let lines: Vec<&SchObject> = buses.chain(harnesses).collect();
    let mut seen = BTreeSet::new();
    let mut dots = Vec::new();
    for o in &lines {
        for p in &o.points {
            if !seen.insert((p.x, p.y)) {
                continue;
            }
            let (n, ends) = meeting(lines.iter().copied(), *p);
            if ends && n >= 3 {
                dots.push((*p, *o));
            }
        }
    }
    let stored: BTreeSet<_> = (sheet.of_kind(SchKind::Junction))
        .map(|j| (j.location.x, j.location.y))
        .collect();
    dots.retain(|(p, _)| !stored.contains(&(p.x, p.y)));
    dots
}
