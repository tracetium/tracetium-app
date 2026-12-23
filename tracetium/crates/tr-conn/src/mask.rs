//! Compile Mask directives (record 211, QUEUE Q-092, KB-0180).
//!
//! An active compile mask hides what it encloses from the compiler: masked parts, wires and net identifiers are not in
//! the netlist, so they are neither checked by Validate nor transferred by Update PCB Document. A collapsed mask is
//! disabled without being deleted.
//!
//! Facts and assumptions (spec of Q-092 in the commit, notes for the auditor):
//! - record 211 with `Location` / `Corner` (two opposite corners, the same keys as a rectangle): seen in the corpus
//!   (one sheet, no other keys than colours) – the record kind is a corpus fact.
//! - the collapsed state is stored as `Collapsed=T`, the key only when true (MEASURED in RefEDA, Q-133,
//!   reports/refeda-session/README.md Item 6e; Properties label "Collapsed and Disabled"); a mask without it is
//!   active.
//! - what the mask hides (MEASURED, Q-133 Item 6e, compile after a fresh project open): a component is hidden only
//!   when it lies wholly inside the mask – here: its location and every pin connection end (hot spot) inside the
//!   rectangle, border included; a partly covered component stays, and each of its pins whose hot spot lies inside
//!   an active mask is left out of the netlist (the component keeps its other pins). A pin whose base and body edge
//!   are inside but whose hot spot is outside stays connected. A wire crossing the mask border stayed connected.
//!   Not measured (kept as before, UNVERIFIED): a wire / bus is hidden when all its vertices are inside, a
//!   single-point object (net label, port, power port, junction, No ERC, directive, bus entry start) when its
//!   location is, a sheet symbol when both corners are; a hot spot exactly on the border counts as inside.
//!   Objects owned by a hidden object go with it.

use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// The enclosing rectangle (min, max) of every active compile mask of the sheet.
pub fn active_masks(sh: &Sheet) -> Vec<(Point, Point)> {
    sh.of_kind(SchKind::CompileMask)
        .filter(|m| is_active(m))
        .filter_map(|m| {
            let c = m.corner?;
            let a = m.location;
            Some((
                Point::new(a.x.min(c.x), a.y.min(c.y)),
                Point::new(a.x.max(c.x), a.y.max(c.y)),
            ))
        })
        .collect()
}

/// Is this compile mask active (not collapsed)? Collapsed = key `Collapsed=T` (MEASURED, see the module notes).
pub fn is_active(m: &SchObject) -> bool {
    !m.props
        .get("Collapsed")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("T"))
}

fn inside(r: &(Point, Point), p: Point) -> bool {
    p.x >= r.0.x && p.x <= r.1.x && p.y >= r.0.y && p.y <= r.1.y
}

/// The points that must all lie under one mask for the object to be hidden (empty = never hidden by itself).
fn key_points(sh: &Sheet, o: &SchObject) -> Vec<Point> {
    use SchKind::*;
    match o.kind {
        Component => {
            let mut v = vec![o.location];
            v.extend(
                sh.children(o.id)
                    .filter(|p| p.kind == Pin)
                    .map(|p| p.pin_end()),
            );
            v
        }
        Wire | Bus => o.points.clone(),
        SheetSymbol => {
            let mut v = vec![o.location];
            v.extend(o.corner);
            v
        }
        NetLabel | Port | PowerPort | Junction | NoErc | ParameterSet | BusEntry => {
            vec![o.location]
        }
        _ => Vec::new(),
    }
}

/// The ids of the top-level objects the sheet's active masks hide (owned objects are not listed; they go with
/// their owner).
pub fn masked_ids(sh: &Sheet) -> Vec<tr_model::sch::SchId> {
    let masks = active_masks(sh);
    if masks.is_empty() {
        return Vec::new();
    }
    sh.live()
        .filter(|o| o.owner.is_none() || sh.get(o.owner.unwrap()).is_none())
        .filter(|o| {
            let pts = key_points(sh, o);
            !pts.is_empty() && masks.iter().any(|r| pts.iter().all(|&p| inside(r, p)))
        })
        .map(|o| o.id)
        .collect()
}

/// The pins an active mask hides from the compiler on components that stay in the design (partly covered): every
/// visible pin whose hot spot lies inside an active mask (MEASURED rule, Q-133). Pins of wholly hidden components
/// are not listed (they go with their owner, see [`masked_ids`]).
pub fn masked_pins(sh: &Sheet) -> Vec<tr_model::sch::SchId> {
    let masks = active_masks(sh);
    if masks.is_empty() {
        return Vec::new();
    }
    let tops = masked_ids(sh);
    sh.of_kind(SchKind::Pin)
        .filter(|p| {
            p.owner.is_some_and(|o| {
                !tops.contains(&o) && sh.get(o).is_some_and(|c| c.kind == SchKind::Component)
            })
        })
        .filter(|p| sh.child_visible(p))
        .filter(|p| {
            let e = p.pin_end();
            masks.iter().any(|r| inside(r, e))
        })
        .map(|p| p.id)
        .collect()
}

/// The sheet as the compiler sees it: a copy whose masked objects (and everything they own) and masked pins of
/// partly covered components are deleted, or `None` when no active mask hides anything (use the sheet itself).
/// Object ids are kept, so messages and cross probes still name the objects of the open sheet.
pub fn masked(sh: &Sheet) -> Option<Sheet> {
    let mut top = masked_ids(sh);
    top.extend(masked_pins(sh));
    if top.is_empty() {
        return None;
    }
    let mut out = sh.clone();
    let mut gone = vec![false; out.objects.len()];
    for id in top {
        if let Some(g) = gone.get_mut(id.0 as usize) {
            *g = true;
        }
    }
    // owners come before their children in file order, but walk to a fixed point to be safe
    loop {
        let mut more = false;
        for i in 0..out.objects.len() {
            if gone[i] {
                continue;
            }
            if let Some(o) = out.objects[i].owner {
                if gone.get(o.0 as usize).copied().unwrap_or(false) {
                    gone[i] = true;
                    more = true;
                }
            }
        }
        if !more {
            break;
        }
    }
    for (o, g) in out.objects.iter_mut().zip(gone) {
        if g {
            o.deleted = true;
        }
    }
    Some(out)
}
