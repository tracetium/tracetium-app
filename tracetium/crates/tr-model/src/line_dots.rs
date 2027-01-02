//! The connection dots of buses and signal harnesses on a schematic sheet. The reference tool draws them by the same
//! rule as the dots of wires, but stores no record for them (measured in 26.10.1): a sheet file holds junction records
//! on wires only. A KiCad sheet holds every dot as a record, so nothing is worked out for it.
//!
//! Licence: MIT OR Apache-2.0.
use crate::sch::{SchKind, SchObject, Sheet};
use crate::units::{Coord, Point, UNITS_PER_MIL};
use std::collections::{BTreeMap, BTreeSet};

/// Record number of a signal harness (`Sheet::additional`).
const SIGNAL_HARNESS: u32 = 218;
/// Diameter (mil) of a dot by the width class of the widest line at it, with the factory settings of the reference tool
/// (dots of wires Smallest, of buses and harnesses Small).
const WIRE_DOT: [Coord; 4] = [40, 40, 60, 100];
const BUS_DOT: [Coord; 4] = [60, 60, 100, 140];
/// Diameter (mil) of a junction that the user placed, by its key `Size`.
const PLACED_DOT: [Coord; 4] = [40, 60, 100, 200];

fn by_class(sizes: [Coord; 4], class: u8) -> Coord {
    sizes[usize::from(class).min(3)] * UNITS_PER_MIL
}

impl Sheet {
    /// Does the file of this sheet hold the dots of its buses as records?
    pub fn stores_bus_dots(&self) -> bool {
        self.file_name.to_ascii_lowercase().ends_with(".kicad_sch")
    }
}

/// Does `p` lie on the segment, but not at one of its ends?
pub fn strictly_inside(p: Point, a: Point, b: Point) -> bool {
    p != a && p != b && on_segment(p, a, b)
}

/// Does `p` lie on the segment `a`–`b`, its ends included? Right for every point a [`Coord`] holds: a damaged sheet can
/// have a line longer than the range.
pub fn on_segment(p: Point, a: Point, b: Point) -> bool {
    if p.x < a.x.min(b.x) || p.x > a.x.max(b.x) || p.y < a.y.min(b.y) || p.y > a.y.max(b.y) {
        return false;
    }
    // in the box of the segment, `p` lies from `a` the way `b` does, so the lengths alone tell; a product of two
    // 64-bit lengths fits
    let product = |m: u64, n: u64| u128::from(m) * u128::from(n);
    product(b.x.abs_diff(a.x), p.y.abs_diff(a.y)) == product(b.y.abs_diff(a.y), p.x.abs_diff(a.x))
}

/// The connections at `p`: a segment of `lines` that ends there counts 1, one that passes through counts 2. Also
/// whether one ends there.
pub fn meeting<'a>(lines: impl Iterator<Item = &'a SchObject>, p: Point) -> (usize, bool) {
    let (mut n, mut ends) = (0, false);
    let segments = lines.flat_map(|o| o.points.windows(2));
    // a corner stored twice is still one corner
    for w in segments.filter(|w| w[0] != w[1]) {
        if w[0] == p || w[1] == p {
            n += 1;
            ends = true;
        } else if strictly_inside(p, w[0], w[1]) {
            n += 2;
        }
    }
    (n, ends)
}

/// A segment and the width class of its line.
type Segment = (Point, Point, u8);

/// The segments of lines, found by a point on them.
#[derive(Default)]
struct Segments {
    /// Horizontal ones by y, vertical ones by x.
    level: BTreeMap<Coord, Vec<Segment>>,
    upright: BTreeMap<Coord, Vec<Segment>>,
    slanted: Vec<Segment>,
}

impl Segments {
    fn new<'a>(lines: impl Iterator<Item = &'a SchObject>) -> Segments {
        let mut all = Segments::default();
        for o in lines {
            let class = match o.kind {
                SchKind::Other(_) => o.props.get_i64("LineWidth").unwrap_or(0).clamp(0, 3) as u8,
                _ => o.line_width,
            };
            for w in o.points.windows(2) {
                let list = match (w[0].x == w[1].x, w[0].y == w[1].y) {
                    (true, true) => continue,
                    (_, true) => all.level.entry(w[0].y).or_default(),
                    (true, _) => all.upright.entry(w[0].x).or_default(),
                    _ => &mut all.slanted,
                };
                list.push((w[0], w[1], class));
            }
        }
        all
    }

    /// The connections at `p` as [`meeting`] counts them, whether a line ends there, and the widest class there.
    fn at(&self, p: Point) -> (usize, bool, u8) {
        let (mut n, mut ends, mut widest) = (0, false, 0);
        let level = self.level.get(&p.y).into_iter().flatten();
        let upright = self.upright.get(&p.x).into_iter().flatten();
        for &(a, b, class) in level.chain(upright).chain(&self.slanted) {
            if a == p || b == p {
                n += 1;
                ends = true;
            } else if strictly_inside(p, a, b) {
                n += 2;
            } else {
                continue;
            }
            widest = widest.max(class);
        }
        (n, ends, widest)
    }
}

/// The sizes of the junction records of a sheet.
pub struct JunctionSizes(Option<Segments>);

impl JunctionSizes {
    pub fn new(sheet: &Sheet) -> JunctionSizes {
        // a KiCad sheet has one size for all
        let sized = !sheet.stores_bus_dots() && sheet.of_kind(SchKind::Junction).next().is_some();
        JunctionSizes(sized.then(|| Segments::new(sheet.of_kind(SchKind::Wire))))
    }

    /// The diameter of the junction `o`: one that the user placed has its own size, another one follows the widest wire.
    pub fn diameter(&self, o: &SchObject) -> Coord {
        let Some(wires) = &self.0 else {
            return by_class(PLACED_DOT, 0);
        };
        if o.props.flag("Locked") {
            let size = o.props.get_i64("Size").unwrap_or(0).clamp(0, 3);
            return by_class(PLACED_DOT, size as u8);
        }
        by_class(WIRE_DOT, wires.at(o.location).2)
    }
}

/// The dots of the buses and signal harnesses that `sheet` has no record for: place and diameter. A bus and a harness
/// that meet get one, too; a wire on either gets none. A junction placed there by the user does not replace the dot.
pub fn line_dots(sheet: &Sheet) -> Vec<(Point, Coord)> {
    if sheet.stores_bus_dots() {
        return Vec::new();
    }
    let buses = sheet.of_kind(SchKind::Bus);
    let extra = sheet.additional.iter().filter(|o| !o.deleted);
    let harnesses = extra.filter(|o| o.kind == SchKind::Other(SIGNAL_HARNESS));
    let lines: Vec<&SchObject> = buses.chain(harnesses).collect();
    let segments = Segments::new(lines.iter().copied());
    let mut seen = BTreeSet::new();
    let mut dots = Vec::new();
    for p in lines.iter().flat_map(|o| &o.points) {
        if !seen.insert((p.x, p.y)) {
            continue;
        }
        let (n, ends, widest) = segments.at(*p);
        if ends && n >= 3 {
            dots.push((*p, by_class(BUS_DOT, widest)));
        }
    }
    dots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sch::SchId;

    fn line(kind: SchKind, points: &[(f64, f64)]) -> SchObject {
        let mut o = SchObject::new(SchId(0), kind);
        o.points = points.iter().map(|&(x, y)| Point::mil(x, y)).collect();
        o
    }

    /// Against the plain rule on every segment of a small grid.
    #[test]
    fn a_point_on_a_segment_and_beside_it() {
        let grid: Vec<Point> = (0..25).map(|i| Point::new(i % 5 - 2, i / 5 - 2)).collect();
        for (&a, &b) in grid.iter().flat_map(|a| grid.iter().map(move |b| (a, b))) {
            for &p in &grid {
                let (u, v) = ((p.x - a.x, p.y - a.y), (p.x - b.x, p.y - b.y));
                let on = u.0 * v.1 == u.1 * v.0 && u.0 * v.0 + u.1 * v.1 <= 0;
                assert_eq!(on_segment(p, a, b), on, "{p:?} {a:?} {b:?}");
                assert_eq!(strictly_inside(p, a, b), on && p != a && p != b);
            }
        }
    }

    #[test]
    fn a_segment_over_the_whole_range_is_no_overflow() {
        let (low, high) = (Coord::MIN, Coord::MAX);
        let (a, b) = (Point::new(low, low), Point::new(high, high));
        assert!(on_segment(Point::new(5, 5), a, b));
        assert!(!on_segment(Point::new(5, 6), a, b));
        assert!(!on_segment(Point::new(high, low), a, b));
        let (a, b) = (Point::new(low, 3), Point::new(high, 3));
        assert!(on_segment(Point::new(7, 3), a, b));
        assert!(!on_segment(Point::new(7, 4), a, b));
    }

    /// The index gives what counting over all lines gives, slanted lines and corners stored twice included.
    #[test]
    fn the_index_counts_like_all_lines() {
        let mut lines = Vec::new();
        for n in 0..120u32 {
            let at = |k: u32| f64::from((n * 7 + k * 13 + n * n * k) % 9);
            let mut points = vec![
                (at(1), at(2)),
                (at(3), at(2)),
                (at(3), at(4)),
                (at(5), at(6)),
            ];
            if n % 5 == 0 {
                points.insert(1, points[1]);
            }
            lines.push(line(SchKind::Bus, &points));
        }
        for few in [3, 10, 40, 120] {
            let index = Segments::new(lines[..few].iter());
            for (x, y) in (0..81).map(|i| (f64::from(i % 9), f64::from(i / 9))) {
                let p = Point::mil(x, y);
                let (n, ends, _) = index.at(p);
                assert_eq!((n, ends), meeting(lines[..few].iter(), p), "{few} {x} {y}");
            }
        }
    }

    #[test]
    fn a_corner_stored_twice_is_no_dot() {
        let points = [(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 100.0)];
        let bus = line(SchKind::Bus, &points);
        assert_eq!(
            meeting([&bus].into_iter(), Point::mil(100.0, 0.0)),
            (2, true)
        );
    }
}
