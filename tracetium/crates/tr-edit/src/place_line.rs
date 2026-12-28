//! Placing a wire or a bus on a sheet that already has some (QUEUE Q-477, measured in RefEDA): a line another one is
//! joined to gets a vertex at the joint, and two wires that meet with their ends become one wire. Two buses stay two.
//!
//! Neither changes what is connected: the points of the lines stay the same, the other objects are not touched.
//!
//! Licence: MIT OR Apache-2.0.

use crate::junctions::incidence;
use crate::{SheetEditor, Txn};
use std::collections::BTreeMap;
use tr_model::line_dots::strictly_inside;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// `line` with a vertex at every point of `at` that lies inside one of its segments; `None` when there is none.
fn with_vertices(line: &[Point], at: &[Point]) -> Option<Vec<Point>> {
    let mut out: Vec<Point> = line.first().copied().into_iter().collect();
    for w in line.windows(2) {
        let from = |p: &Point| p.x.abs_diff(w[0].x).max(p.y.abs_diff(w[0].y));
        let inside = |p: &&Point| strictly_inside(**p, w[0], w[1]);
        let mut new: Vec<Point> = at.iter().filter(inside).copied().collect();
        new.sort_by_key(from);
        new.dedup();
        out.extend(new);
        out.push(w[1]);
    }
    (out.len() > line.len()).then_some(out)
}

/// `a` (ends at the joint) continued by `b` (starts there); the joint stays a vertex only where the line turns.
fn joined(a: &[Point], b: &[Point]) -> Vec<Point> {
    let mut out = a.to_vec();
    if let ([.., before, joint], [_, after, ..]) = (a, b) {
        if strictly_inside(*joint, *before, *after) {
            out.pop();
        }
    }
    out.extend(b.iter().skip(1));
    out
}

fn ends_at(o: &SchObject, p: Point) -> bool {
    o.points.len() >= 2 && (o.points.first() == Some(&p) || o.points.last() == Some(&p))
}

/// The wire the end `p` of `new` is joined to: the only other thing there is the end of one wire that looks the same.
fn partner(sheet: &Sheet, new: &SchObject, p: Point) -> Option<usize> {
    let own = |w: &&[Point]| w[0] == p || w[1] == p || strictly_inside(p, w[0], w[1]);
    if new.points.windows(2).filter(own).count() != 1 || incidence(sheet, p, false).0 != 1 {
        return None;
    }
    let mut here = sheet.live().filter(|o| o.location == p);
    if here.any(|o| o.kind == SchKind::Junction) {
        return None;
    }
    sheet.objects.iter().position(|o| {
        !o.deleted
            && !o.locked
            && o.kind == SchKind::Wire
            && o.owner == new.owner
            && (o.line_width, o.color, o.style) == (new.line_width, new.color, new.style)
            && ends_at(o, p)
    })
}

impl SheetEditor {
    /// Add the placed wire or bus `new` as one undo step; the ID of the wire it became part of, else its own. On a
    /// KiCad sheet, where every segment is its own wire, the line is only added.
    pub fn place_line(&mut self, mut new: SchObject, label: &str) -> SchId {
        let kicad = self.sheet.file_name.to_ascii_lowercase();
        let (Some(&first), Some(&last)) = (new.points.first(), new.points.last()) else {
            return self.add(new, label);
        };
        if kicad.ends_with(".kicad_sch") {
            return self.add(new, label);
        }
        // index -> state before the edit; the objects themselves are changed in place
        let mut before: BTreeMap<usize, SchObject> = BTreeMap::new();
        if let Some(points) = with_vertices(&new.points, &new.points) {
            new.points = points;
        }
        for (i, o) in self.sheet.objects.iter_mut().enumerate() {
            if o.deleted || o.locked || o.kind != new.kind {
                continue;
            }
            if let Some(points) = with_vertices(&o.points, &[first, last]) {
                before.insert(i, o.clone());
                o.points = points;
                o.touch();
            }
        }
        // the wire the new one is part of by now
        let mut whole: Option<usize> = None;
        if new.kind == SchKind::Wire && first != last {
            let partners = [first, last].map(|p| (p, partner(&self.sheet, &new, p)));
            for (p, other) in partners {
                let Some(i) = other.filter(|i| Some(*i) != whole) else {
                    continue;
                };
                let old = self.sheet.objects[i].clone();
                let mut line = match whole {
                    Some(w) => self.sheet.objects[w].points.clone(),
                    None => new.points.clone(),
                };
                let points = if old.points.last() == Some(&p) {
                    if line.first() != Some(&p) {
                        line.reverse();
                    }
                    joined(&old.points, &line)
                } else {
                    if line.last() != Some(&p) {
                        line.reverse();
                    }
                    joined(&line, &old.points)
                };
                // the older wire stays with its properties, the other one is deleted
                let keep = whole.map_or(i, |w| w.min(i));
                if let Some(gone) = whole.map(|w| w.max(i)) {
                    let o = &mut self.sheet.objects[gone];
                    before.entry(gone).or_insert_with(|| o.clone());
                    o.deleted = true;
                }
                let o = &mut self.sheet.objects[keep];
                before.entry(keep).or_insert_with(|| o.clone());
                o.points = points;
                o.touch();
                whole = Some(keep);
            }
        }
        let mut changes: Vec<_> = before
            .into_iter()
            .map(|(i, b)| (i, Some(b), Some(self.sheet.objects[i].clone())))
            .collect();
        let id = match whole {
            Some(i) => self.sheet.objects[i].id,
            None => {
                let i = self.sheet.objects.len();
                new.id = SchId(i as u32);
                new.touch();
                self.sheet.objects.push(new.clone());
                let id = new.id;
                changes.push((i, None, Some(new)));
                id
            }
        };
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
        id
    }
}
