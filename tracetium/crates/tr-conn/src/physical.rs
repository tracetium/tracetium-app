//! Show Physical Differences (QUEUE Q-104, P-sch-pcb-0121): two versions of one schematic sheet or one board
//! compared object by object – a purely visual comparison, no change order.
//!
//! * Sheets: top-level objects matched by `UniqueID` (else by kind + location + text); a matched object is changed
//!   when its place, size, vertices or text – or the text of one of its children (designator, parameters) – differ.
//! * Boards: components by designator (moved / rotated / other side / other footprint); free tracks, arcs, vias,
//!   pads and texts by their geometry (two objects at the same place with the same size are the same object).
//!
//! Pure: two models in, a list out. Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::{Board, ObjectId, Point};

/// Which version holds a difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PhysKind {
    /// The object exists in the first version only.
    ExtraFirst,
    /// The object exists in the second version only.
    ExtraSecond,
    Changed,
}

impl PhysKind {
    pub const ALL: [PhysKind; 3] = [
        PhysKind::ExtraFirst,
        PhysKind::ExtraSecond,
        PhysKind::Changed,
    ];
}

/// An object of one version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysRef {
    Sheet(SchId),
    Board(ObjectId),
}

/// One physical difference.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysDiff {
    pub kind: PhysKind,
    /// What the object is, in words ("Wire (3 vertices)", "R1 moved 2.54 mm").
    pub text: String,
    pub first: Option<PhysRef>,
    pub second: Option<PhysRef>,
    /// Where the object is (first version when it has it, else second).
    pub at: Point,
}

fn sheet_name(o: &SchObject) -> String {
    let mut s = format!("{:?}", o.kind);
    let t = if o.kind == SchKind::Component {
        o.name.clone()
    } else {
        o.text.clone()
    };
    if !t.trim().is_empty() {
        s.push_str(&format!(" {}", t.trim()));
    }
    if o.points.len() > 1 {
        s.push_str(&format!(" ({} vertices)", o.points.len()));
    }
    s
}

fn sheet_sig(sh: &Sheet, o: &SchObject) -> String {
    let kids: Vec<String> = sh
        .children(o.id)
        .filter(|c| matches!(c.kind, SchKind::Designator | SchKind::Parameter))
        .map(|c| format!("{}={}", c.name, c.text))
        .collect();
    format!(
        "{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}",
        o.location,
        o.corner,
        o.points,
        o.orientation,
        o.text,
        o.name,
        o.mirrored,
        kids.join(";")
    )
}

/// Does `b` lie somewhere else than `a`? A wire with a corner dragged is changed, not moved.
fn has_moved(a: &SchObject, b: &SchObject) -> bool {
    // wide enough for any two coordinates a damaged file can hold
    let shift = |p: Point, q: Point| {
        let apart = |p, q| i128::from(q) - i128::from(p);
        (apart(p.x, q.x), apart(p.y, q.y))
    };
    let d = shift(a.anchor(), b.anchor());
    let along = a.points.len() == b.points.len()
        && a.points
            .iter()
            .zip(&b.points)
            .all(|(p, q)| shift(*p, *q) == d);
    d != (0, 0) && along
}

fn top_level(sh: &Sheet) -> Vec<&SchObject> {
    sh.objects
        .iter()
        .filter(|o| !o.deleted && o.owner.is_none() && o.kind != SchKind::Sheet)
        .collect()
}

/// Compare two versions of a sheet.
pub fn sheets(a: &Sheet, b: &Sheet) -> Vec<PhysDiff> {
    let key = |o: &SchObject| -> String {
        match o.props.get("UniqueID").filter(|u| !u.is_empty()) {
            Some(u) => format!("U:{u}"),
            None => format!("S:{:?}|{:?}|{}|{:?}", o.kind, o.location, o.text, o.points),
        }
    };
    let mut bm: BTreeMap<String, Vec<&SchObject>> = BTreeMap::new();
    for o in top_level(b) {
        bm.entry(key(o)).or_default().push(o);
    }
    let mut out = Vec::new();
    for o in top_level(a) {
        let k = key(o);
        match bm
            .get_mut(&k)
            .and_then(|v| (!v.is_empty()).then(|| v.remove(0)))
        {
            Some(x) => {
                if sheet_sig(a, o) != sheet_sig(b, x) {
                    let what = if has_moved(o, x) { "moved" } else { "changed" };
                    out.push(PhysDiff {
                        kind: PhysKind::Changed,
                        text: format!("{} {what}", sheet_name(o)),
                        first: Some(PhysRef::Sheet(o.id)),
                        second: Some(PhysRef::Sheet(x.id)),
                        at: o.anchor(),
                    });
                }
            }
            None => out.push(PhysDiff {
                kind: PhysKind::ExtraFirst,
                text: sheet_name(o),
                first: Some(PhysRef::Sheet(o.id)),
                second: None,
                at: o.anchor(),
            }),
        }
    }
    for v in bm.values() {
        for x in v {
            out.push(PhysDiff {
                kind: PhysKind::ExtraSecond,
                text: sheet_name(x),
                first: None,
                second: Some(PhysRef::Sheet(x.id)),
                at: x.anchor(),
            });
        }
    }
    out.sort_by(|x, y| x.kind.cmp(&y.kind).then_with(|| x.text.cmp(&y.text)));
    out
}

/// Free primitives of a board by geometry signature.
fn board_prims(b: &Board) -> Vec<(String, String, ObjectId, Point)> {
    let mut v = Vec::new();
    for t in b.tracks().iter().filter(|t| t.component.is_none()) {
        v.push((
            format!("T|{:?}|{:?}|{:?}|{}", t.layer, t.start, t.end, t.width),
            format!("Track {:?}", t.layer),
            ObjectId::from(t.id),
            t.start,
        ));
    }
    for t in b.arcs().iter().filter(|t| t.component.is_none()) {
        v.push((
            format!(
                "A|{:?}|{:?}|{}|{:?}|{:?}|{}",
                t.layer, t.center, t.radius, t.start_angle, t.end_angle, t.width
            ),
            format!("Arc {:?}", t.layer),
            ObjectId::from(t.id),
            t.center,
        ));
    }
    for t in b.vias().iter() {
        v.push((
            format!("V|{:?}|{}|{}", t.position, t.diameter, t.hole),
            "Via".to_string(),
            ObjectId::from(t.id),
            t.position,
        ));
    }
    for t in b.pads().iter().filter(|t| t.component.is_none()) {
        v.push((
            format!("P|{:?}|{}|{:?}", t.position, t.name, t.stack),
            format!("Pad {}", t.name),
            ObjectId::from(t.id),
            t.position,
        ));
    }
    for t in b.texts().iter().filter(|t| t.component.is_none()) {
        v.push((
            format!("X|{:?}|{:?}|{}|{}", t.layer, t.position, t.height, t.text),
            format!("Text {}", t.text),
            ObjectId::from(t.id),
            t.position,
        ));
    }
    v
}

/// Compare two versions of a board.
pub fn boards(a: &Board, b: &Board) -> Vec<PhysDiff> {
    let mut out = Vec::new();
    let bc: BTreeMap<&str, &tr_model::Component> = b
        .components()
        .iter()
        .filter(|c| !c.designator.is_empty())
        .map(|c| (c.designator.as_str(), c))
        .collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for c in a.components().iter().filter(|c| !c.designator.is_empty()) {
        match bc.get(c.designator.as_str()) {
            Some(x) => {
                seen.insert(x.designator.as_str());
                let mut what: Vec<String> = Vec::new();
                if c.position != x.position {
                    let d = tr_model::units::to_mm(c.position.x.saturating_sub(x.position.x))
                        .hypot(tr_model::units::to_mm(
                            c.position.y.saturating_sub(x.position.y),
                        ));
                    what.push(format!("moved {d:.3} mm"));
                }
                if format!("{:?}", c.rotation) != format!("{:?}", x.rotation) {
                    what.push("rotated".into());
                }
                if c.side != x.side {
                    what.push("other side".into());
                }
                if c.footprint != x.footprint {
                    what.push(format!("footprint {} -> {}", c.footprint, x.footprint));
                }
                if !what.is_empty() {
                    out.push(PhysDiff {
                        kind: PhysKind::Changed,
                        text: format!("{} {}", c.designator, what.join(", ")),
                        first: Some(PhysRef::Board(ObjectId::from(c.id))),
                        second: Some(PhysRef::Board(ObjectId::from(x.id))),
                        at: c.position,
                    });
                }
            }
            None => out.push(PhysDiff {
                kind: PhysKind::ExtraFirst,
                text: format!("Component {}", c.designator),
                first: Some(PhysRef::Board(ObjectId::from(c.id))),
                second: None,
                at: c.position,
            }),
        }
    }
    for x in b.components().iter().filter(|c| !c.designator.is_empty()) {
        if !seen.contains(x.designator.as_str())
            && !a.components().iter().any(|c| c.designator == x.designator)
        {
            out.push(PhysDiff {
                kind: PhysKind::ExtraSecond,
                text: format!("Component {}", x.designator),
                first: None,
                second: Some(PhysRef::Board(ObjectId::from(x.id))),
                at: x.position,
            });
        }
    }
    let mut bp: BTreeMap<String, Vec<(String, ObjectId, Point)>> = BTreeMap::new();
    for (k, t, id, at) in board_prims(b) {
        bp.entry(k).or_default().push((t, id, at));
    }
    for (k, t, id, at) in board_prims(a) {
        match bp
            .get_mut(&k)
            .and_then(|v| (!v.is_empty()).then(|| v.remove(0)))
        {
            Some(_) => {}
            None => out.push(PhysDiff {
                kind: PhysKind::ExtraFirst,
                text: t,
                first: Some(PhysRef::Board(id)),
                second: None,
                at,
            }),
        }
    }
    for v in bp.into_values() {
        for (t, id, at) in v {
            out.push(PhysDiff {
                kind: PhysKind::ExtraSecond,
                text: t,
                first: None,
                second: Some(PhysRef::Board(id)),
                at,
            });
        }
    }
    out.sort_by(|x, y| x.kind.cmp(&y.kind).then_with(|| x.text.cmp(&y.text)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wire_is_moved_only_when_all_of_it_lies_elsewhere() {
        let wire = |points: &[(f64, f64)]| {
            let mut o = SchObject::new(SchId(1), SchKind::Wire);
            o.points = points.iter().map(|p| Point::mil(p.0, p.1)).collect();
            o
        };
        let before = wire(&[(100.0, 100.0), (400.0, 100.0)]);
        let moved = wire(&[(100.0, 300.0), (400.0, 300.0)]);
        let longer = wire(&[(0.0, 100.0), (400.0, 100.0)]);
        assert!(has_moved(&before, &moved));
        assert!(!has_moved(&before, &longer));
        assert!(!has_moved(&before, &before));
    }

    #[test]
    fn a_damaged_sheet_with_coordinates_at_the_limits_is_compared() {
        let sheet = |points: [Point; 2]| {
            let mut o = SchObject::new(SchId(1), SchKind::Wire);
            o.points = points.to_vec();
            o.props.set("UniqueID", "ABCDEFGH");
            Sheet {
                file_name: "A.SchDoc".into(),
                width: 0,
                height: 0,
                fonts: Vec::new(),
                snap_grid: 0,
                visible_grid: 0,
                area_color: 0,
                border: false,
                objects: vec![o],
                header: Default::default(),
                raw_header: None,
                additional: Vec::new(),
            }
        };
        let (low, high) = (Point::new(i64::MIN, 0), Point::new(i64::MAX, 0));
        for (a, b) in [
            ([low, Point::ORIGIN], [high, Point::ORIGIN]),
            ([Point::ORIGIN, high], [Point::new(5, 0), high]),
        ] {
            let d = sheets(&sheet(a), &sheet(b));
            assert_eq!(d.len(), 1);
            assert!(d[0].text.ends_with("changed"), "{}", d[0].text);
        }
    }
}
