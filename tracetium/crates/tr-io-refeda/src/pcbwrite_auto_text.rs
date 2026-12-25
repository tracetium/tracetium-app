//! PcbDoc writer: the designator and comment strings with an automatic place ([`tr_model::auto_text`]). A child module
//! of `pcbwrite` (G23 split).
//!
//! Such a string does not turn with its component, so its record gets its own position and angle; the number of the
//! place is in the component record (`NAMEAUTOPOSITION` / `COMMENTAUTOPOSITION`).
use super::*;
use tr_model::TextRole;

const KEYS: [(TextRole, &str); 2] = [
    (TextRole::Designator, "NAMEAUTOPOSITION"),
    (TextRole::Comment, "COMMENTAUTOPOSITION"),
];

/// Automatic place of the string of component `c`, as its record says it.
fn code_of(b: &Board, c: tr_model::ComponentId, role: TextRole) -> Option<u8> {
    b.texts()
        .iter()
        .find(|t| t.component == Some(c) && t.role == role && t.is_component_string())
        .map(|t| t.auto_place.map_or(0, |a| a.code()))
}

/// The record `t` of an added component says the automatic places its strings have. A record that says the same stays
/// as it is; no key means 0.
pub(super) fn set_places(t: &mut Vec<u8>, c: tr_model::ComponentId, e: &Board) {
    for (role, key) in KEYS {
        let code = code_of(e, c, role).unwrap_or(0);
        let old = crate::records::parse_props(t).get_i64(key);
        if old.unwrap_or(0) != i64::from(code) {
            set_or_add_key(t, key, &code.to_string());
        }
    }
}

/// Plans the records of the strings with an automatic place that differ between `expect` (the file with its components
/// moved, turned and flipped as in `e`) and `e`.
pub(super) fn plan(
    expect: &mut BoardBuilder,
    e: &Board,
    map: &crate::pcbdoc::SourceMap,
    st: &mut Structure,
) -> crate::Result<()> {
    let record = |id: tr_model::ObjectId| {
        let found = map.recs.get(&id.0).copied();
        found.ok_or_else(|| err("changed text has no source record (not read from this file)"))
    };
    for t in e.texts().iter().filter(|t| t.is_component_string()) {
        let Some(old) = expect.board().texts().get(t.id).cloned() else {
            continue;
        };
        if old.auto_place.is_none() && t.auto_place.is_none() || old.component != t.component {
            continue;
        }
        if old.auto_place != t.auto_place {
            let key = KEYS.iter().find(|(role, _)| *role == t.role);
            if let Some((c, (_, key))) = t.component.zip(key) {
                let code = t.auto_place.map_or(0, |a| a.code());
                let ix = record(c.into())?.1;
                let keys = st.comp_keys.entry(ix).or_default();
                keys.push((*key, code.to_string()));
            }
        }
        let units = |p: Point| (to_refeda(p.x), to_refeda(p.y));
        let moved = units(old.position) != units(t.position);
        if moved || old.rotation != t.rotation {
            let edits = st.props.entry(record(t.id.into())?).or_default();
            if moved {
                let (x, y) = units(t.position);
                edits.i32s.extend([(13, x), (17, y)]);
            }
            if old.rotation != t.rotation {
                edits.f64s.push((27, t.rotation));
            }
        }
        if let Some(x) = expect.text_mut(t.id) {
            (x.position, x.rotation, x.auto_place) = (t.position, t.rotation, t.auto_place);
        }
    }
    Ok(())
}
