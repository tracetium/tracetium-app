//! Auto-junctions (P-schematic-0061 / P-schematic-0057): the junction dots the editor places and removes
//! by itself, the "Break Wires At Autojunctions" option and junction-aware delete.
//!
//! Rule (checked against every junction of the corpus sheets, a local reference test): an auto-junction sits
//! on every point where a wire ENDS (end point or corner vertex, a pin end, a power port) and at least three
//! connections meet – a wire segment ending at the point counts 1, a segment passing through it counts 2, a pin end /
//! power port counts 1. A plain crossing of two wires (nothing ends there) is not a junction. Buses follow the same rule
//! among themselves, but get a record on a KiCad sheet only: elsewhere their dots are drawn, not stored
//! ([`tr_model::line_dots`]). In the file an auto-junction is a junction record WITHOUT `Locked=T`
//! (corpus: 306 such records, no UniqueID); a junction the user placed carries `Locked=T` and is never touched here.
//!
//! [`SheetEditor`] keeps the auto-junctions in step after every edit (inside the same undo step, see
//! `SheetEditor::push`): only points near the edited objects are re-evaluated, so a file whose junctions differ from
//! this rule elsewhere is left as it was. With [`SheetEditor::break_wires`] a wire passing through a new auto-junction
//! is cut there into two wires; when an auto-junction disappears and exactly two collinear wire ends remain at its
//! point, the two wires are merged back into one (junction-aware delete).
//!
//! Licence: MIT OR Apache-2.0.

use crate::SheetEditor;
use std::collections::BTreeSet;
use tr_model::line_dots::{meeting, strictly_inside};
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// A junction the user placed (Place › Junction): `Locked=T` – the auto-junction logic never moves or removes it.
pub fn is_manual(o: &SchObject) -> bool {
    o.kind == SchKind::Junction && o.props.flag("Locked")
}

/// Connections meeting at `p` for wires (`bus = false`: wire segments, shown pin ends, power ports) or buses.
/// Returns (count, something ends at p).
pub fn incidence(sheet: &Sheet, p: Point, bus: bool) -> (usize, bool) {
    let kind = if bus { SchKind::Bus } else { SchKind::Wire };
    let lines = sheet.live().filter(|o| o.kind == kind);
    let (mut n, mut ends) = meeting(lines, p);
    for o in sheet.live().filter(|_| !bus) {
        let hot = match o.kind {
            SchKind::Pin => sheet.child_visible(o) && o.pin_end() == p,
            SchKind::PowerPort => o.location == p,
            _ => false,
        };
        if hot {
            n += 1;
            ends = true;
        }
    }
    (n, ends)
}

/// Whether an auto-junction belongs at `p` (wires or buses).
pub fn wants_junction(sheet: &Sheet, p: Point, bus: bool) -> bool {
    let (n, ends) = incidence(sheet, p, bus);
    ends && n >= 3
}

/// Did the buses have a dot at `p` before `changes` were made to the sheet?
fn had_bus_dot(sheet: &Sheet, changes: &[Change], p: Point) -> bool {
    let touched: BTreeSet<usize> = changes.iter().map(|c| c.0).collect();
    let same = (sheet.objects.iter().enumerate())
        .filter(|(i, _)| !touched.contains(i))
        .map(|(_, o)| o);
    // the first change of an object has its state before the step
    let mut first = BTreeSet::new();
    let old = changes.iter().filter(|c| first.insert(c.0));
    let all = same.chain(old.filter_map(|c| c.1.as_ref()));
    let (n, ends) = meeting(all.filter(|o| o.kind == SchKind::Bus && !o.deleted), p);
    ends && n >= 3
}

/// Every point of the sheet where an auto-junction belongs (sorted, wires and buses together).
pub fn auto_junction_points(sheet: &Sheet) -> Vec<Point> {
    let mut cand: BTreeSet<(i64, i64, bool)> = BTreeSet::new();
    for o in sheet.live() {
        match o.kind {
            SchKind::Wire | SchKind::Bus => {
                for p in &o.points {
                    cand.insert((p.x, p.y, o.kind == SchKind::Bus));
                }
            }
            SchKind::Pin if sheet.child_visible(o) => {
                let p = o.pin_end();
                cand.insert((p.x, p.y, false));
            }
            SchKind::PowerPort => {
                cand.insert((o.location.x, o.location.y, false));
            }
            _ => {}
        }
    }
    let mut v: Vec<Point> = cand
        .into_iter()
        .filter(|(x, y, bus)| wants_junction(sheet, Point::new(*x, *y), *bus))
        .map(|(x, y, _)| Point::new(x, y))
        .collect();
    v.sort_by_key(|p| (p.x, p.y));
    v.dedup();
    v
}

/// Points worth re-evaluating after `objs` changed (their states before and after an edit): their vertices / hot
/// spots and every vertex or hot spot of another object lying on one of their segments.
pub(crate) fn candidates(sheet: &Sheet, objs: &[&SchObject]) -> BTreeSet<(i64, i64)> {
    let mut c: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut segs: Vec<(Point, Point)> = Vec::new();
    for o in objs {
        match o.kind {
            SchKind::Wire | SchKind::Bus => {
                for p in &o.points {
                    c.insert((p.x, p.y));
                }
                segs.extend(o.points.windows(2).map(|w| (w[0], w[1])));
            }
            SchKind::Pin => {
                let p = o.pin_end();
                c.insert((p.x, p.y));
            }
            SchKind::PowerPort | SchKind::Junction => {
                c.insert((o.location.x, o.location.y));
            }
            _ => {}
        }
    }
    if !segs.is_empty() {
        for o in sheet.live() {
            let pts: Vec<Point> = match o.kind {
                SchKind::Wire | SchKind::Bus => o.points.clone(),
                SchKind::Pin => vec![o.pin_end()],
                SchKind::PowerPort | SchKind::Junction => vec![o.location],
                _ => continue,
            };
            for p in pts {
                if segs
                    .iter()
                    .any(|(a, b)| *a == p || *b == p || strictly_inside(p, *a, *b))
                {
                    c.insert((p.x, p.y));
                }
            }
        }
    }
    c
}

/// A new auto-junction record at `p` (record 29, colour 128, no UniqueID, not locked – as the corpus stores them).
pub fn auto_junction(p: Point) -> SchObject {
    let mut o = SchObject::new(tr_model::sch::SchId(0), SchKind::Junction);
    o.location = p;
    o.owner_part = -1;
    o.color = 128;
    o.props.set("RECORD", "29");
    o.props.set("OwnerPartId", "-1");
    o.props.set("Location.X", (p.x / UNIT).to_string());
    o.props.set("Location.Y", (p.y / UNIT).to_string());
    o.props.set("Color", "128");
    o
}

/// One changed object: its index, before and after.
type Change = (usize, Option<SchObject>, Option<SchObject>);

/// File unit of 10 mil in model coordinates (the writer re-syncs Location from the typed field anyway).
const UNIT: i64 = tr_model::units::UNITS_PER_MIL * 10;

impl SheetEditor {
    /// Bring the auto-junctions at `points` in step with the wiring; with `break_wires` cut wires that pass through a
    /// new junction and merge two collinear wire ends left alone by a removed one. Returns the changes made (index,
    /// before, after), already applied to the sheet. `done` = the changes of the step so far.
    pub(crate) fn sync_auto_junctions(
        &mut self,
        points: &BTreeSet<(i64, i64)>,
        done: &[Change],
    ) -> Vec<Change> {
        // a symbol has no wiring: pins that share one end (the sources of a power transistor) get no dot in the library
        if self.sheet.file_name.ends_with(".SchLib") {
            return Vec::new();
        }
        let mut changes = Vec::new();
        let bus_records = self.sheet.stores_bus_dots();
        for &(x, y) in points {
            let p = Point::new(x, y);
            for bus in [false, true] {
                let want = wants_junction(&self.sheet, p, bus);
                // junctions are shared by wires and buses: a bus point never removes a wire junction and the reverse
                let other = wants_junction(&self.sheet, p, !bus);
                let here: Vec<usize> = self
                    .sheet
                    .objects
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| !o.deleted && o.kind == SchKind::Junction && o.location == p)
                    .map(|(i, _)| i)
                    .collect();
                let manual = here.iter().any(|i| is_manual(&self.sheet.objects[*i]));
                let autos: Vec<usize> = here
                    .iter()
                    .copied()
                    .filter(|i| !is_manual(&self.sheet.objects[*i]))
                    .collect();
                if want {
                    if autos.is_empty() && !manual && (!bus || bus_records) {
                        let i = self.sheet.objects.len();
                        let mut j = auto_junction(p);
                        j.id = tr_model::sch::SchId(i as u32);
                        j.touch();
                        self.sheet.objects.push(j.clone());
                        changes.push((i, None, Some(j)));
                    }
                    if self.break_wires {
                        changes.extend(self.cut_wires_at(p, bus));
                    }
                } else if !other {
                    let removed = !autos.is_empty() || (bus && had_bus_dot(&self.sheet, done, p));
                    for i in autos {
                        let before = self.sheet.objects[i].clone();
                        let mut after = before.clone();
                        after.deleted = true;
                        self.sheet.objects[i] = after.clone();
                        changes.push((i, Some(before), Some(after)));
                    }
                    if removed {
                        changes.extend(self.merge_wires_at(p, bus));
                    }
                }
            }
        }
        changes
    }

    /// Cut every wire (bus) that passes through `p` into two wires at `p`.
    fn cut_wires_at(&mut self, p: Point, bus: bool) -> Vec<Change> {
        let kind = if bus { SchKind::Bus } else { SchKind::Wire };
        let mut changes = Vec::new();
        let n = self.sheet.objects.len();
        for i in 0..n {
            let o = &self.sheet.objects[i];
            if o.deleted || o.kind != kind {
                continue;
            }
            // the cut position: an inner vertex at p, or the inside of a segment
            let pts = o.points.clone();
            let cut = (1..pts.len().saturating_sub(1))
                .find(|k| pts[*k] == p)
                .map(|k| (k, false))
                .or_else(|| {
                    pts.windows(2)
                        .position(|w| strictly_inside(p, w[0], w[1]))
                        .map(|k| (k + 1, true))
                });
            let Some((k, insert)) = cut else { continue };
            let (mut first, mut second) = (pts[..k].to_vec(), pts[k..].to_vec());
            if insert {
                first.push(p);
                second.insert(0, p);
            } else {
                first.push(p);
            }
            let before = o.clone();
            let mut a = before.clone();
            a.points = first;
            a.touch();
            let mut b = before.clone();
            b.points = second;
            b.id = tr_model::sch::SchId(self.sheet.objects.len() as u32);
            b.props.remove("UniqueID");
            b.touch();
            self.sheet.objects[i] = a.clone();
            changes.push((i, Some(before), Some(a)));
            let j = self.sheet.objects.len();
            self.sheet.objects.push(b.clone());
            changes.push((j, None, Some(b)));
        }
        changes
    }

    /// Exactly two wires (buses) end at `p` with collinear end segments and nothing else is there: join them.
    fn merge_wires_at(&mut self, p: Point, bus: bool) -> Vec<Change> {
        let kind = if bus { SchKind::Bus } else { SchKind::Wire };
        let (n, _) = incidence(&self.sheet, p, bus);
        if n != 2 {
            return Vec::new();
        }
        let ends: Vec<usize> = self
            .sheet
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| {
                !o.deleted
                    && o.kind == kind
                    && o.points.len() >= 2
                    && (o.points[0] == p || *o.points.last().unwrap() == p)
            })
            .map(|(i, _)| i)
            .collect();
        if ends.len() != 2 {
            return Vec::new();
        }
        let (ia, ib) = (ends[0], ends[1]);
        let mut a = self.sheet.objects[ia].points.clone();
        let mut b = self.sheet.objects[ib].points.clone();
        if a[0] == p {
            a.reverse();
        }
        if *b.last().unwrap() == p {
            b.reverse();
        }
        // a ends at p, b starts at p: collinear and continuing (not folding back)
        let (pa, pb) = (a[a.len() - 2], b[1]);
        if pa == p || pb == p {
            return Vec::new();
        }
        let (u, v) = ((p.x - pa.x, p.y - pa.y), (pb.x - p.x, pb.y - p.y));
        let cross = u.0 as i128 * v.1 as i128 - u.1 as i128 * v.0 as i128;
        let dot = u.0 as i128 * v.0 as i128 + u.1 as i128 * v.1 as i128;
        if cross != 0 || dot <= 0 {
            return Vec::new();
        }
        // the joint vertex is redundant on a straight run
        a.pop();
        a.extend(b.into_iter().skip(1));
        let mut changes = Vec::new();
        let before_a = self.sheet.objects[ia].clone();
        let mut after_a = before_a.clone();
        after_a.points = a;
        after_a.touch();
        self.sheet.objects[ia] = after_a.clone();
        changes.push((ia, Some(before_a), Some(after_a)));
        let before_b = self.sheet.objects[ib].clone();
        let mut after_b = before_b.clone();
        after_b.deleted = true;
        self.sheet.objects[ib] = after_b.clone();
        changes.push((ib, Some(before_b), Some(after_b)));
        changes
    }
}
