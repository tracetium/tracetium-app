//! One colour for a whole STEP model: a mechanical part of an assembly that is shown in another colour than its file.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeSet, HashSet};

use crate::assembly::{find_roots, rep_context_in};
use crate::p21::{Param, Record, StepFile};
use crate::style::item_colours;

/// The things of a model that carry a colour of their own when their faces have none.
const BODIES: [&str; 4] = [
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "FACETED_BREP",
    "SHELL_BASED_SURFACE_MODEL",
];

/// A copy of `f` in which everything has the colour `rgb` (0 to 1, as COLOUR_RGB stores it): the colours in the file
/// become this one, and a body without a colour gets it.
pub fn recoloured(f: &StepFile, rgb: [f64; 3]) -> StepFile {
    let colour = || {
        let mut params = vec![Param::text("")];
        params.extend(rgb.map(Param::Real));
        Record::simple("COLOUR_RGB", params)
    };
    let mut out = f.clone();
    for r in out.entities.values_mut() {
        if r.is("COLOUR_RGB") || r.is("DRAUGHTING_PRE_DEFINED_COLOUR") {
            *r = colour();
        }
    }
    let has = item_colours(f);
    let bodies: BTreeSet<u64> = BODIES
        .iter()
        .flat_map(|name| f.ids_of(name))
        .filter(|id| !has.contains_key(id))
        .collect();
    if bodies.is_empty() {
        return out;
    }
    // Numbers the file neither has nor refers to: a reference to a missing record must stay one, else a damaged shape
    // would pass for a sound one. Counting on from the highest number could run out of numbers.
    let mut used: HashSet<u64> = f.entities.keys().copied().collect();
    for r in f.entities.values() {
        r.for_each_ref(&mut |id| {
            used.insert(id);
        });
    }
    let mut free = (1..).filter(|id| !used.contains(id));
    let mut add = |r: Record| {
        let next = free.next().unwrap_or(u64::MAX);
        out.entities.insert(next, r);
        next
    };
    let list = |id: u64| Param::List(vec![Param::Ref(id)]);
    let c = add(colour());
    let none = || Param::text("");
    let c = add(Record::simple(
        "FILL_AREA_STYLE_COLOUR",
        vec![none(), Param::Ref(c)],
    ));
    let c = add(Record::simple("FILL_AREA_STYLE", vec![none(), list(c)]));
    let c = add(Record::simple(
        "SURFACE_STYLE_FILL_AREA",
        vec![Param::Ref(c)],
    ));
    let c = add(Record::simple("SURFACE_SIDE_STYLE", vec![none(), list(c)]));
    let both = Param::Enum("BOTH".into());
    let c = add(Record::simple(
        "SURFACE_STYLE_USAGE",
        vec![both, Param::Ref(c)],
    ));
    let style = add(Record::simple(
        "PRESENTATION_STYLE_ASSIGNMENT",
        vec![list(c)],
    ));
    let styled: Vec<Param> = bodies
        .into_iter()
        .map(|b| vec![none(), list(style), Param::Ref(b)])
        .map(|params| Param::Ref(add(Record::simple("STYLED_ITEM", params))))
        .collect();
    let context = find_roots(f)
        .first()
        .and_then(|root| rep_context_in(f, root.rep));
    if let Some(context) = context {
        add(Record::simple(
            "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION",
            vec![none(), Param::List(styled), Param::Ref(context)],
        ));
    }
    out
}
