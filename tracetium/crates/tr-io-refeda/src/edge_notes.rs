//! Notes of the board reader about distances from the board edge a file states as negative (Q-438).
//!
//! A damaged file can hold a negative pull-back of a plane or a negative Board Outline Clearance. Pours and planes
//! take such a distance as 0, so that no copper is made outside the board; the value itself stays as the file has it.
use tr_model::rule_record::length_text;
use tr_model::{Board, Layer, RuleKind};

/// One sentence for every negative pull-back of a plane layer and every enabled Board Outline Clearance rule with a
/// negative distance, planes first, in the order of the stack and of the rules.
pub(crate) fn negative_edge_distances(b: &Board) -> Vec<String> {
    let st = b.stackup();
    let planes = st.plane_pullback.iter().filter(|(_, d)| **d < 0);
    let mut notes: Vec<String> = planes
        .map(|(ix, d)| {
            format!(
                "plane layer {}: the pull-back distance {} is negative, the plane takes it as 0",
                st.layer_name(Layer::Copper(*ix)),
                length_text(*d)
            )
        })
        .collect();
    for r in b.rules().iter().filter(|r| r.enabled) {
        if let RuleKind::BoardOutlineClearance { gap } = r.kind {
            if gap < 0 {
                notes.push(format!(
                    "rule {}: the distance from the board edge {} is negative, pours and planes take it as 0",
                    r.name,
                    length_text(gap)
                ));
            }
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mil;

    /// A four-layer board with the pull-back of layer 1 and a Board Outline Clearance record as a file states them.
    fn board(pullback: tr_model::Coord, gap: &str, enabled: &str) -> Board {
        let mut b = Board::builder(4, mil(62.0));
        let mut st = b.board().stackup().clone();
        st.plane_pullback.insert(1, pullback);
        st.plane_pullback.insert(2, mil(20.0));
        b.stackup(st);
        let raw = [
            ("RULEKIND", "BoardOutlineClearance"),
            ("NAME", "edge"),
            ("ENABLED", enabled),
            ("SCOPE1EXPRESSION", "All"),
            ("SCOPE2EXPRESSION", "All"),
            ("GAP", gap),
        ];
        b.add_rule_record(None, raw.map(|(k, v)| (k.into(), v.into())).to_vec());
        b.build()
    }

    #[test]
    fn a_negative_pull_back_and_a_negative_edge_rule_are_said_with_their_values() {
        let notes = negative_edge_distances(&board(mil(-30.0), "-214748.3647mil", "TRUE"));
        assert_eq!(notes.len(), 2, "{notes:?}");
        let name = board(0, "0mil", "TRUE")
            .stackup()
            .layer_name(Layer::Copper(1));
        assert_eq!(
            notes[0],
            format!("plane layer {name}: the pull-back distance -30mil is negative, the plane takes it as 0")
        );
        assert_eq!(
            notes[1],
            "rule edge: the distance from the board edge -214748.3647mil is negative, pours and planes take it as 0"
        );
    }

    #[test]
    fn zero_and_positive_distances_and_a_rule_that_is_off_are_not_said() {
        assert!(negative_edge_distances(&board(0, "0mil", "TRUE")).is_empty());
        assert!(negative_edge_distances(&board(mil(20.0), "10mil", "TRUE")).is_empty());
        assert!(negative_edge_distances(&board(0, "-1mil", "FALSE")).is_empty());
        assert_eq!(negative_edge_distances(&board(0, "-1mil", "TRUE")).len(), 1);
    }
}
