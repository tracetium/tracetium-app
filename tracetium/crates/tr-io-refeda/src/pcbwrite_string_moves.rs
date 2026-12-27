//! The designator and comment strings of a component that were moved or turned on their own.
use super::{from_refeda, norm_deg, to_refeda, Structure};
use crate::pcbdoc::SourceMap;
use tr_model::{Board, BoardBuilder, Point};

/// Patches the place of such a string, after the component's own change, in its text record. The component no longer
/// places it (`…AUTOPOSITION` 0 = manual).
pub(super) fn plan_string_moves(
    expect: &mut BoardBuilder,
    e: &Board,
    map: &SourceMap,
    st: &mut Structure,
) {
    for x in e.texts().iter() {
        let auto_key = match x.role {
            tr_model::TextRole::Designator => "NAMEAUTOPOSITION",
            tr_model::TextRole::Comment => "COMMENTAUTOPOSITION",
            tr_model::TextRole::Free => continue,
        };
        let (Some(c), Some(y)) = (x.component, expect.board().texts().get(x.id).cloned()) else {
            continue;
        };
        let at = Point::new(
            from_refeda(to_refeda(x.position.x)),
            from_refeda(to_refeda(x.position.y)),
        );
        let turned = norm_deg(x.rotation - y.rotation) != 0.0;
        if at == y.position && !turned {
            continue;
        }
        let recs = (
            map.recs.get(&tr_model::ObjectId::from(x.id).0),
            map.recs.get(&tr_model::ObjectId::from(c).0),
        );
        // a component added in this session writes its texts from the board as it is
        let (Some(&text_rec), Some(&(_, comp_ix))) = recs else {
            continue;
        };
        let pp = st.props.entry(text_rec).or_default();
        pp.i32s.push((13, to_refeda(at.x)));
        pp.i32s.push((17, to_refeda(at.y)));
        if turned {
            pp.f64s.push((27, x.rotation));
        }
        st.comp_keys
            .entry(comp_ix)
            .or_default()
            .push((auto_key, "0".to_string()));
        if let Some(t) = expect.text_mut(x.id) {
            t.position = at;
            if turned {
                t.rotation = x.rotation;
            }
        }
    }
}
