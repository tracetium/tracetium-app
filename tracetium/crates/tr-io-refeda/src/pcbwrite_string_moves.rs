//! The designator and comment strings of a component that were moved or turned on their own.
use super::{
    angles::same_place, err, from_refeda, norm_deg, snap_component_to_file_grid, text_place,
    to_refeda, AddComp, Structure, Tpl,
};
use crate::pcbdoc::SourceMap;
use tr_model::{Board, BoardBuilder, ComponentId, Point, TextRole};

/// The key of a component record that says where the component places its string of this role; none for a free text.
fn auto_key(role: TextRole) -> Option<&'static str> {
    match role {
        TextRole::Designator => Some("NAMEAUTOPOSITION"),
        TextRole::Comment => Some("COMMENTAUTOPOSITION"),
        TextRole::Free => None,
    }
}

/// Patches the place of such a string, after the component's own change, in its text record. The component no longer
/// places it (`…AUTOPOSITION` 0 = manual) when it was placed by hand, however near that is to where the component would
/// have it. A place that differs without such a note counts when it is more than the rounding of the component's turns.
pub(super) fn plan_string_moves(
    expect: &mut BoardBuilder,
    e: &Board,
    map: &SourceMap,
    st: &mut Structure,
) {
    for x in e.texts().iter() {
        let Some(auto_key) = auto_key(x.role) else {
            continue;
        };
        let (Some(c), Some(y)) = (x.component, expect.board().texts().get(x.id).cloned()) else {
            continue;
        };
        let at = Point::new(
            from_refeda(to_refeda(x.position.x)),
            from_refeda(to_refeda(x.position.y)),
        );
        let turned = x.rotation != y.rotation;
        let by_hand = e.hand_placed_strings().contains(&x.id);
        if at == y.position && !turned && !by_hand {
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
        if by_hand || !same_place(at, y.position) || !same_turn(x.rotation, y.rotation) {
            let keys = st.comp_keys.entry(comp_ix).or_default();
            keys.push((auto_key, "0".to_string()));
        }
        if let Some(t) = expect.text_mut(x.id) {
            t.position = at;
            if turned {
                t.rotation = x.rotation;
            }
        }
    }
}

/// The place keys an added component does not take over from the record of its template component: those of the strings
/// that were placed by hand or do not stand as the template's would after the move, turn or flip of the copy.
pub(super) fn manual_strings(orig: &Board, e: &Board, a: &AddComp) -> Vec<&'static str> {
    let by_hand = |role: TextRole| {
        let own = |x: &tr_model::Text| x.component == Some(a.id) && x.role == role;
        let noted = |x: &tr_model::Text| e.hand_placed_strings().contains(&x.id);
        e.texts().iter().any(|x| own(x) && noted(x))
    };
    let roles = [TextRole::Designator, TextRole::Comment].into_iter();
    let (Tpl::File(ti), Some(_)) = (a.tpl, &a.own_texts) else {
        let roles = roles.filter(|role| by_hand(*role));
        return roles.filter_map(auto_key).collect();
    };
    let Some(t) = orig.components().iter().nth(ti) else {
        return Vec::new();
    };
    let mut m = BoardBuilder::new(orig.copper_count().max(2), 0);
    let id = m.add_component_copy(t, &orig.component_parts(t.id));
    if let Some(axis) = a.xf.mirror {
        m.flip_component(id, axis);
    }
    if a.xf.theta != 0.0 {
        m.rotate_component(id, a.xf.pivot, a.xf.theta);
        snap_component_to_file_grid(&mut m, id);
    }
    m.translate(id, a.xf.d);
    let places = |b: &Board, c: ComponentId, role: TextRole| -> Vec<(Point, f64)> {
        (b.texts().iter())
            .filter(|x| x.component == Some(c) && x.role == role)
            .map(|x| (x.position, x.rotation))
            .collect()
    };
    let stays = |role: &TextRole| {
        if by_hand(*role) {
            return false;
        }
        let mut left = places(e, a.id, *role);
        let found = places(m.board(), id, *role).into_iter().all(|p| {
            let same = |q: &(Point, f64)| same_place(p.0, q.0) && same_turn(p.1, q.1);
            left.iter().position(same).map(|k| left.remove(k)).is_some()
        });
        found && left.is_empty()
    };
    roles
        .filter(|role| !stays(role))
        .filter_map(auto_key)
        .collect()
}

/// The record `r` of a copied text `id`, moved with its component already, gets the place it has when it was placed by
/// hand. Everything else of the record stays, the font too. True when it is aligned anew
/// ([`text_place::alignment_follows`]).
pub(super) fn place_copied(r: &mut [u8], e: &Board, id: tr_model::TextId) -> crate::Result<bool> {
    let text = e.texts().get(id);
    let Some(x) = text.filter(|_| e.hand_placed_strings().contains(&id)) else {
        return Ok(false);
    };
    let before = r.to_vec();
    let g = text_place::geometry(r)?;
    let mut put = |at: usize, bytes: &[u8]| {
        let field = g.get_mut(at..at + bytes.len());
        field.map(|f| f.copy_from_slice(bytes))
    };
    let written = (put(13, &unit(x.position.x)?))
        .and(put(17, &unit(x.position.y)?))
        .and(put(27, &x.rotation.to_le_bytes()));
    written.ok_or_else(|| err("text record too short"))?;
    text_place::moved_alone(g);
    text_place::alignment_follows(&before, r, false)
}

/// A coordinate as the record holds it.
fn unit(v: tr_model::Coord) -> crate::Result<[u8; 4]> {
    let v = i32::try_from(to_refeda(v));
    v.map(i32::to_le_bytes)
        .map_err(|_| err("a text stands outside the range of the file"))
}

/// The two angles differ by no more than the rounding of a few additions. The file holds an angle in full, so any turn
/// made by hand is larger.
fn same_turn(a: f64, b: f64) -> bool {
    let d = norm_deg(a - b);
    d.min(360.0 - d) < 1e-9
}
