//! Surface colours from STEP presentation entities (STYLED_ITEM chains).

use crate::p21::{Param, StepFile};
use std::collections::HashMap;

fn refs(p: Option<&Param>) -> Vec<u64> {
    match p {
        Some(Param::List(l)) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Some(Param::Ref(r)) => vec![*r],
        _ => vec![],
    }
}

fn predefined(name: &str) -> Option<[f32; 3]> {
    Some(match name.to_ascii_lowercase().as_str() {
        "red" => [1.0, 0.0, 0.0],
        "green" => [0.0, 1.0, 0.0],
        "blue" => [0.0, 0.0, 1.0],
        "yellow" => [1.0, 1.0, 0.0],
        "magenta" => [1.0, 0.0, 1.0],
        "cyan" => [0.0, 1.0, 1.0],
        "black" => [0.0, 0.0, 0.0],
        "white" => [1.0, 1.0, 1.0],
        _ => return None,
    })
}

/// Depth-first search from a style entity to the first colour it contains
/// (depth ≤ 12). Each record is searched again only when reached at a smaller
/// depth than before (a record that found nothing with more depth left
/// cannot find anything with less) – run 13: a style listing itself six
/// times was 6^12 paths.
///
/// `nothing` is shared by all searches of one file (run 14): a record whose
/// search at depth d completed without a colour is not searched again at depth
/// ≥ d by later searches – 20 000 styled items sharing a colourless style that
/// leads into the solid walked the solid 20 000 times (0.65 s for a QFN).
/// (A style graph with a cycle may then miss a colour reachable only through
/// the cycle; such graphs are defective anyway – `vet::cycle`.)
fn colour_in(f: &StepFile, id: u64, nothing: &mut HashMap<u64, usize>) -> Option<[f32; 3]> {
    colour_in_d(f, id, 0, &mut HashMap::new(), nothing)
}

fn colour_in_d(
    f: &StepFile,
    id: u64,
    depth: usize,
    seen: &mut HashMap<u64, usize>,
    nothing: &mut HashMap<u64, usize>,
) -> Option<[f32; 3]> {
    if depth > 12 {
        return None;
    }
    if nothing.get(&id).is_some_and(|&d| d <= depth) {
        return None;
    }
    match seen.get(&id) {
        Some(&d) if d <= depth => return None,
        _ => {
            seen.insert(id, depth);
        }
    }
    let r = f.get(id)?;
    if let Some(p) = r.part("COLOUR_RGB") {
        let c = |i: usize| p.params.get(i).and_then(|x| x.as_f64()).unwrap_or(0.5) as f32;
        return Some([c(1), c(2), c(3)]);
    }
    if let Some(p) = r.part("DRAUGHTING_PRE_DEFINED_COLOUR") {
        return p
            .params
            .first()
            .and_then(|x| x.as_str())
            .and_then(predefined);
    }
    // curve styles describe edges, not surfaces
    if r.is("CURVE_STYLE") {
        return None;
    }
    let mut kids = vec![];
    r.for_each_ref(&mut |x| kids.push(x));
    let c = kids
        .into_iter()
        .find_map(|k| colour_in_d(f, k, depth + 1, seen, nothing));
    if c.is_none() {
        nothing.insert(id, depth);
    }
    c
}

/// Map representation item id (solid, shell, face …) → RGB surface colour.
/// OVER_RIDING_STYLED_ITEMs win over plain STYLED_ITEMs.
pub fn item_colours(f: &StepFile) -> HashMap<u64, [f32; 3]> {
    let mut base = HashMap::new();
    let mut over = HashMap::new();
    let mut nothing = HashMap::new();
    for r in f.entities.values() {
        let Some(si) = r
            .part("STYLED_ITEM")
            .or_else(|| r.part("OVER_RIDING_STYLED_ITEM"))
        else {
            continue;
        };
        let Some(item) = si.params.get(2).and_then(|x| x.as_ref_id()) else {
            continue;
        };
        let colour = refs(si.params.get(1))
            .into_iter()
            .find_map(|s| colour_in(f, s, &mut nothing));
        if let Some(c) = colour {
            if r.is("OVER_RIDING_STYLED_ITEM") {
                over.insert(item, c);
            } else {
                base.entry(item).or_insert(c);
            }
        }
    }
    base.extend(over);
    base
}
