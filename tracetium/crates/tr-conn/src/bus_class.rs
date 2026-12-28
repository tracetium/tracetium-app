//! The net classes of the named buses of one sheet (QUEUE Q-487), measured in the reference tool.
//!
//! A section is a piece of bus lines that touch, with its label. Sections of one base name (`X[7..8]`, `X[8..9]`) are
//! one class, named from the lowest to the highest number (`X[7..9]`, over a gap too); a label alone keeps its name as
//! drawn (`E[3..0]`). With separate classes for the sections every label has its class, and each of them holds the nets
//! of all sections of the base name – only a label inside the range of another one (`A[0..1]` of `A[0..3]`) holds its
//! own nets. That last rule was seen on one bus only: UNVERIFIED.
//!
//! The range of the label counts, not the nets that exist: `G[0..3]` lists G3 although nothing is connected to it.
//!
//! Licence: MIT OR Apache-2.0.

use crate::classes::BusIn;
use std::collections::{BTreeMap, BTreeSet};

/// A bus label taken apart: (base name, lowest number, highest number).
fn range(label: &str) -> Option<(&str, i64, i64)> {
    let (base, rest) = label.split_once('[')?;
    let (a, b) = rest.strip_suffix(']')?.split_once("..")?;
    let (a, b): (i64, i64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    Some((base, a.min(b), a.max(b)))
}

/// The classes of the labelled buses `buses` (one per section, with all members its label names). A class none of whose
/// members is in `exists` is left out (not measured).
pub(crate) fn classes(
    buses: &[BusIn],
    separate: bool,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<BusIn> {
    /// The sections of one base name: label → members.
    type Sections<'a> = BTreeMap<&'a str, &'a Vec<String>>;
    let mut bases: BTreeMap<&str, Sections<'_>> = BTreeMap::new();
    for (label, members) in buses {
        if let Some((base, ..)) = range(label) {
            bases.entry(base).or_default().insert(label, members);
        }
    }
    let mut out = Vec::new();
    for (base, sections) in &bases {
        let spans: Vec<(i64, i64)> = sections
            .keys()
            .filter_map(|l| range(l).map(|(_, a, b)| (a, b)))
            .collect();
        let all: BTreeSet<&String> = sections.values().copied().flatten().collect();
        let all: Vec<String> = all.into_iter().cloned().collect();
        if separate || sections.len() == 1 {
            for ((label, own), (a, b)) in sections.iter().zip(&spans) {
                let inside = spans
                    .iter()
                    .any(|(x, y)| (x, y) != (a, b) && x <= a && b <= y);
                let members = if inside { (*own).clone() } else { all.clone() };
                out.push((label.to_string(), members));
            }
        } else {
            let low = spans.iter().map(|s| s.0).min().unwrap_or(0);
            let high = spans.iter().map(|s| s.1).max().unwrap_or(0);
            out.push((format!("{base}[{low}..{high}]"), all));
        }
    }
    out.retain(|(_, members)| members.iter().any(|m| exists(m)));
    out
}

/// Where the nets of a labelled bus are among the classes, see [`class_of`].
pub(crate) enum Holder<'a> {
    /// The class named like the label.
    Own(&'a str),
    /// The one class the sections of the label's base name made together (its name is not the label).
    Sections(&'a str),
}

/// The class among `classes` that holds the bus labelled `label`: the class of that name, else (sections of one base
/// name made one class) the class of the same base name whose range holds the label's range. Which nets the reference
/// tool scopes a directive rule of such a section to is not measured, so the caller gives no rule there (PR 200 r2-1).
pub(crate) fn class_of<'a>(label: &str, classes: &'a [BusIn]) -> Option<Holder<'a>> {
    if let Some((name, _)) = classes.iter().find(|(name, _)| name == label) {
        return Some(Holder::Own(name));
    }
    let (base, a, b) = range(label)?;
    classes
        .iter()
        .map(|(name, _)| name.as_str())
        .find(|name| {
            range(name).is_some_and(|(other, low, high)| other == base && low <= a && b <= high)
        })
        .map(Holder::Sections)
}

/// The labels of the other sections of the base name of `label` among `buses`, each once, in order.
pub(crate) fn sections_beside<'a>(label: &str, buses: &'a [BusIn]) -> Vec<&'a str> {
    let Some((base, ..)) = range(label) else {
        return Vec::new();
    };
    let found: BTreeSet<&str> = buses
        .iter()
        .map(|(l, _)| l.as_str())
        .filter(|l| *l != label && range(l).is_some_and(|(other, ..)| other == base))
        .collect();
    found.into_iter().collect()
}
