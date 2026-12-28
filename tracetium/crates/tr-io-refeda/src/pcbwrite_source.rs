//! The schematic source of an added component in its `Components6` record. Part of `pcbwrite`.
//!
//! A component placed by hand in RefEDA has none of the keys `SOURCEDESIGNATOR`, `SOURCEUNIQUEID` and
//! `SOURCEHIERARCHICALPATH`; the reader gives such a component no [`tr_model::SourceLink`]. One of them, even empty,
//! would give it one, so its copy gets none either.
use super::*;
use crate::unicode_keys;

const KEYS: [&str; 3] = [
    "SOURCEDESIGNATOR",
    "SOURCEUNIQUEID",
    "SOURCEHIERARCHICALPATH",
];

/// Sets `|key=value` in the record text `t` (see [`unicode_keys::set`]). A value the record already has keeps its
/// bytes.
pub(super) fn set_text_key(t: &mut Vec<u8>, key: &str, value: &str) -> crate::Result<()> {
    let has = |(k, v): &(String, String)| k == key && v == value;
    if unicode_keys::props(t).0.iter().any(has) {
        return Ok(());
    }
    unicode_keys::set(t, key, Some(value))
}

/// Designator of the schematic part: the kept `SourceDesignator`, else the board designator.
fn source_designator(comp: &tr_model::Component) -> &str {
    (comp.parameters.get("SourceDesignator")).unwrap_or(&comp.designator)
}

/// Removes the source keys of a component without a source; false for one that has a source. Only the link decides:
/// any of the keys, even `SOURCEDESIGNATOR` alone, would read back as a link (a hand-placed part keeps a designator).
fn without_source(t: &mut Vec<u8>, comp: &tr_model::Component) -> crate::Result<bool> {
    let none = comp.source.is_none();
    if none {
        for k in KEYS {
            unicode_keys::set(t, k, None)?;
        }
    }
    Ok(none)
}

/// The three keys as the model has them (a component placed from a footprint).
pub(super) fn source_link_keys(t: &mut Vec<u8>, comp: &tr_model::Component) -> crate::Result<()> {
    if without_source(t, comp)? {
        return Ok(());
    }
    let link = comp.source.clone().unwrap_or_default();
    set_text_key(t, KEYS[0], source_designator(comp))?;
    set_text_key(t, KEYS[1], &link.unique_id)?;
    set_text_key(t, KEYS[2], &link.hierarchical_path)
}

/// The same in the record copied from another component of the file: the copy is not that schematic part, so its link
/// is cut; a key the record does not have and that would be empty is not added.
pub(super) fn copy_source_keys(t: &mut Vec<u8>, comp: &tr_model::Component) -> crate::Result<()> {
    if without_source(t, comp)? {
        return Ok(());
    }
    set_text_key(t, KEYS[0], source_designator(comp))?;
    let link = comp.source.clone().unwrap_or_default();
    for (k, v) in [
        (KEYS[1], ""),
        (KEYS[2], link.hierarchical_path.as_str()),
        ("SOURCECOMPONENTLIBRARY", link.component_library.as_str()),
    ] {
        let has = String::from_utf8_lossy(t).contains(&format!("|{k}="));
        if has || !v.is_empty() {
            set_text_key(t, k, v)?;
        }
    }
    Ok(())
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
