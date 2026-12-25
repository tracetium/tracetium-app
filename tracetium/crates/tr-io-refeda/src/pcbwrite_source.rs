//! The schematic source of an added component in its `Components6` record. Part of `pcbwrite`.
//!
//! A component placed by hand in RefEDA has none of the keys `SOURCEDESIGNATOR`, `SOURCEUNIQUEID` and
//! `SOURCEHIERARCHICALPATH`; the reader gives such a component no [`tr_model::SourceLink`]. One of them, even empty,
//! would give it one, so its copy gets none either.
use super::*;

const KEYS: [&str; 3] = [
    "SOURCEDESIGNATOR",
    "SOURCEUNIQUEID",
    "SOURCEHIERARCHICALPATH",
];

/// Sets the text `key` of the record text `t` in the form the file has for it ([`crate::unicode_keys`]). A `%UTF8%`
/// copy of the old value (older files of this program) goes with it, it would win on reading.
pub(super) fn set_text_key(t: &mut Vec<u8>, key: &str, value: &str) -> crate::Result<()> {
    let has = |(k, v): &(String, String)| k == key && v == value;
    if crate::unicode_keys::props(t).0.iter().any(has) {
        return Ok(());
    }
    remove_key_any_case(t, &format!("%UTF8%{key}"));
    crate::unicode_keys::set(t, key, Some(value))
}

/// Designator of the schematic part: the kept `SourceDesignator`, else the board designator.
fn source_designator(comp: &tr_model::Component) -> &str {
    (comp.parameters.get("SourceDesignator")).unwrap_or(&comp.designator)
}

/// Removes the source keys of a component without a source; false for one that has a source.
fn without_source(t: &mut Vec<u8>, comp: &tr_model::Component) -> crate::Result<bool> {
    let none = comp.source.is_none() && source_designator(comp).is_empty();
    if none {
        for k in KEYS {
            crate::unicode_keys::set(t, k, None)?;
            remove_key_any_case(t, &format!("%UTF8%{k}"));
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
    set_text_key(t, KEYS[2], &link.hierarchical_path)?;
    Ok(())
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
