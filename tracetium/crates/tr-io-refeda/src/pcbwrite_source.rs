//! The schematic source of an added component in its `Components6` record. Part of `pcbwrite`.
//!
//! A component placed by hand in RefEDA has none of the keys `SOURCEDESIGNATOR`, `SOURCEUNIQUEID` and
//! `SOURCEHIERARCHICALPATH`; the reader gives such a component no [`tr_model::SourceLink`]. One of them, even empty,
//! would give it one, so its copy gets none either.
use super::copies::remove_key_any_case;
use super::*;
use crate::records::{parse_props, write_text_record};
use tr_model::sch::Props;

const KEYS: [&str; 3] = [
    "SOURCEDESIGNATOR",
    "SOURCEUNIQUEID",
    "SOURCEHIERARCHICALPATH",
];

/// Sets `|key=value` in the record text `t` the way the file holds text: Windows-1252, and for what that cannot hold
/// `?` with a `%UTF8%` copy. A value the record already has keeps its bytes; an old `%UTF8%` copy goes with its value,
/// it would win on reading.
pub(super) fn set_text_key(t: &mut Vec<u8>, key: &str, value: &str) {
    let has = |(k, v): &(String, String)| k == key && v == value;
    if parse_props(t).0.iter().any(has) {
        return;
    }
    remove_key_any_case(t, &format!("%UTF8%{key}"));
    let rec = write_text_record(&Props(vec![(key.into(), value.into())]));
    let field = &rec[4..rec.len() - 1];
    let pat = format!("|{key}=");
    let at = t.windows(pat.len()).position(|w| w == pat.as_bytes());
    let end = |t: &[u8], from: usize| {
        let rest = t[from..].iter().position(|b| matches!(b, b'|' | 0));
        rest.map_or(t.len(), |n| from + n)
    };
    let (from, to) = match at {
        Some(at) => (at, end(t, at + 1)),
        None => {
            let n = t.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            (n, n)
        }
    };
    t.splice(from..to, field.iter().copied());
}

/// Designator of the schematic part: the kept `SourceDesignator`, else the board designator.
fn source_designator(comp: &tr_model::Component) -> &str {
    (comp.parameters.get("SourceDesignator")).unwrap_or(&comp.designator)
}

/// Removes the source keys of a component without a source; false for one that has a source. Only the link decides:
/// any of the keys, even `SOURCEDESIGNATOR` alone, would read back as a link (a hand-placed part keeps a designator).
fn without_source(t: &mut Vec<u8>, comp: &tr_model::Component) -> bool {
    let none = comp.source.is_none();
    if none {
        for k in KEYS {
            remove_key_any_case(t, k);
            remove_key_any_case(t, &format!("%UTF8%{k}"));
        }
    }
    none
}

/// The three keys as the model has them (a component placed from a footprint).
pub(super) fn source_link_keys(t: &mut Vec<u8>, comp: &tr_model::Component) {
    if without_source(t, comp) {
        return;
    }
    let link = comp.source.clone().unwrap_or_default();
    set_text_key(t, KEYS[0], source_designator(comp));
    set_text_key(t, KEYS[1], &link.unique_id);
    set_text_key(t, KEYS[2], &link.hierarchical_path);
}

/// The same in the record copied from another component of the file: the copy is not that schematic part, so its link
/// is cut; a key the record does not have and that would be empty is not added.
pub(super) fn copy_source_keys(t: &mut Vec<u8>, comp: &tr_model::Component) {
    if without_source(t, comp) {
        return;
    }
    set_text_key(t, KEYS[0], source_designator(comp));
    let link = comp.source.clone().unwrap_or_default();
    for (k, v) in [
        (KEYS[1], ""),
        (KEYS[2], link.hierarchical_path.as_str()),
        ("SOURCECOMPONENTLIBRARY", link.component_library.as_str()),
    ] {
        let has = String::from_utf8_lossy(t).contains(&format!("|{k}="));
        if has || !v.is_empty() {
            set_text_key(t, k, v);
        }
    }
}

/// The board the self-check expects for added components without a link: the file has no `SOURCEDESIGNATOR` for them,
/// so the reader gives one with a designator text the empty `SourceDesignator` it gives every hand-placed part (the
/// model of a footprint placed by the editor may lack it). `None` when nothing changes.
pub(super) fn expected_unlinked(e: &Board, n_oc: usize) -> Option<Board> {
    let named = |c: &tr_model::Component| {
        e.texts().iter().any(|t| {
            let shown = !t.text.is_empty() && !t.text.starts_with('.');
            t.component == Some(c.id) && t.role == tr_model::TextRole::Designator && shown
        })
    };
    let fix: Vec<_> = (e.components().iter().skip(n_oc))
        .filter(|c| {
            c.source.is_none() && !c.parameters.contains_key("SourceDesignator") && named(c)
        })
        .map(|c| c.id)
        .collect();
    if fix.is_empty() {
        return None;
    }
    let mut b = BoardBuilder::from_board(e.clone());
    for id in fix {
        if let Some(c) = b.component_mut(id) {
            c.parameters
                .insert("SourceDesignator".into(), String::new());
        }
    }
    Some(b.build())
}
