//! Which designator and comment strings were placed by hand. The place alone cannot tell: the rounding of many turns of
//! the component moves its strings a little too, and may cancel out a small move.
use super::{Board, BoardBuilder};
use crate::ids::TextId;
use crate::pcb::TextRole;
use crate::units::Angle;

impl Board {
    /// The designator and comment strings of components moved or turned on their own since the board was read.
    pub fn hand_placed_strings(&self) -> &std::collections::BTreeSet<TextId> {
        &self.hand_placed_strings
    }
}

impl BoardBuilder {
    /// Turn the string `id` on its own to the angle `to`.
    pub fn turn_string(&mut self, id: TextId, to: Angle) -> bool {
        let Some(x) = self.text_mut(id) else {
            return false;
        };
        let turned = x.rotation != to;
        x.rotation = to;
        if turned {
            self.note_hand_placed(id);
        }
        true
    }

    /// Notes a move of `id` by hand, if it is a string its component places.
    pub(super) fn note_hand_placed(&mut self, id: TextId) {
        let text = self.b.texts.get(id);
        if text.is_some_and(|t| t.component.is_some() && t.role != TextRole::Free) {
            self.b.hand_placed_strings.insert(id);
        }
    }
}
