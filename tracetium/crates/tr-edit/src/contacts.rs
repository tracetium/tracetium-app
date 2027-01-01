//! Moves that do not take the wires along (Edit › Align, Edit › Move › Move Selection by X, Y):
//! the objects are put where the caller says, as one undo step, and the editor tells how many connection points came
//! apart and how many new ones came about – nothing on the sheet shows it at a glance.
//!
//! Licence: MIT OR Apache-2.0.

use crate::{SheetEditor, Txn};
use std::collections::{BTreeMap, BTreeSet};
use tr_model::line_dots::on_segment;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// What a move did to the connections of the moved objects: counted are the points of the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContactChange {
    /// Points where two objects were connected before the move and are not any more.
    pub lost: usize,
    /// Points where two objects touch now that did not touch before.
    pub made: usize,
}

type Contacts = BTreeMap<(usize, usize), (i64, i64)>;

/// The points `o` connects at: its hot spots, both ends of a port as the netlist has them, both ends of a bus entry.
/// (A drag stretches wires at the hot spots alone, so they are not extended there.)
pub fn connection_points(sheet: &Sheet, o: &SchObject) -> Vec<Point> {
    match o.kind {
        SchKind::Junction => Vec::new(), // joins others, see `contacts`
        SchKind::Pin if !sheet.child_visible(o) => Vec::new(),
        SchKind::Port => tr_conn::port_points(o).to_vec(),
        SchKind::BusEntry => std::iter::once(o.location).chain(o.corner).collect(),
        _ => SheetEditor::hot_spots(sheet, o),
    }
}

/// The pairs of objects that connect by touching, with (one of) their points: an end ([`connection_points`]: shown pin end, wire
/// vertex, net label, power port, port, sheet entry, bus entry) on an end or on a wire / bus segment of the other
/// object, and two lines that cross at a junction. Only pairs with an object of `moved`; a wire and a bus do not
/// connect. The junction itself is no partner: moved off a T it leaves the two wires connected.
fn contacts(sheet: &Sheet, moved: &BTreeSet<usize>) -> Contacts {
    let line = |o: &SchObject| matches!(o.kind, SchKind::Wire | SchKind::Bus);
    let mut spots: Vec<(Point, usize)> = Vec::new();
    for (i, o) in sheet.objects.iter().enumerate() {
        if !o.deleted {
            spots.extend(connection_points(sheet, o).into_iter().map(|p| (p, i)));
        }
    }
    // moving a junction can part two lines that stay
    let dots = moved
        .iter()
        .any(|i| sheet.objects[*i].kind == SchKind::Junction);
    spots.sort_by_key(|(p, i)| (p.x, p.y, *i));
    let mut found = Contacts::new();
    let mut on = |b: usize, from: Point, to: Point| {
        let (x0, x1) = (from.x.min(to.x), from.x.max(to.x));
        let start = spots.partition_point(|(p, _)| p.x < x0);
        for &(p, a) in spots[start..].iter().take_while(|(p, _)| p.x <= x1) {
            let (oa, ob) = (&sheet.objects[a], &sheet.objects[b]);
            let asked = moved.contains(&a) || moved.contains(&b) || (dots && line(oa) && line(ob));
            if a == b || !asked || !on_segment(p, from, to) {
                continue;
            }
            if line(oa) && line(ob) && oa.kind != ob.kind {
                continue;
            }
            found.entry((a.min(b), a.max(b))).or_insert((p.x, p.y));
        }
    };
    for (i, o) in sheet.objects.iter().enumerate().filter(|(_, o)| line(o)) {
        if !o.deleted {
            o.points.windows(2).for_each(|w| on(i, w[0], w[1]));
        }
    }
    for &(p, i) in spots.iter().filter(|(_, i)| !line(&sheet.objects[*i])) {
        on(i, p, p);
    }
    for j in sheet.of_kind(SchKind::Junction) {
        let p = j.location;
        let through: Vec<usize> = (sheet.objects.iter().enumerate())
            .filter(|(_, o)| !o.deleted && line(o))
            .filter(|(_, o)| o.points.windows(2).any(|w| on_segment(p, w[0], w[1])))
            .map(|(i, _)| i)
            .collect();
        for (k, &a) in through.iter().enumerate() {
            for &b in &through[k + 1..] {
                let same = sheet.objects[a].kind == sheet.objects[b].kind;
                if same && (dots || moved.contains(&a) || moved.contains(&b)) {
                    found.entry((a, b)).or_insert((p.x, p.y));
                }
            }
        }
    }
    found
}

/// Points of the pairs of `a` that `b` does not have.
fn gone(a: &Contacts, b: &Contacts) -> usize {
    a.iter()
        .filter(|(pair, _)| !b.contains_key(pair))
        .map(|(_, p)| *p)
        .collect::<BTreeSet<_>>()
        .len()
}

impl SheetEditor {
    /// Put the objects `moved` (existing objects with their new place, matched by ID; give the children of a part
    /// too) on the sheet as ONE undo step. Attached wires stay where they are; the result says what that did to the
    /// connections. `None` = nothing differs, no undo step.
    pub fn place_without_wires(
        &mut self,
        moved: Vec<SchObject>,
        label: &str,
    ) -> Option<ContactChange> {
        let mut new: BTreeMap<usize, SchObject> = BTreeMap::new();
        for o in moved {
            if let Some(i) = self.index(o.id).filter(|i| self.sheet.objects[*i] != o) {
                new.insert(i, o);
            }
        }
        if new.is_empty() {
            return None;
        }
        let ids: BTreeSet<usize> = new.keys().copied().collect();
        let before = contacts(&self.sheet, &ids);
        let mut changes = Vec::new();
        for (i, mut o) in new {
            o.touch();
            let old = std::mem::replace(&mut self.sheet.objects[i], o.clone());
            changes.push((i, Some(old), Some(o)));
        }
        let after = contacts(&self.sheet, &ids);
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
        Some(ContactChange {
            lost: gone(&before, &after),
            made: gone(&after, &before),
        })
    }
}
