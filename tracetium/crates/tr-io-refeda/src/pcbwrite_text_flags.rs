//! Which designator and comment texts of a board are hidden, per component. Collected in one pass over the texts:
//! asking all texts again for every component made the save of a large board grow with the square of its size.
use std::collections::HashMap;
use tr_model::{Board, ComponentId, TextId, TextRole};

/// The texts of one role with their `hidden` state, in the order of the board.
type Flags = Vec<(TextId, bool)>;

pub(super) struct TextFlags {
    designators: HashMap<ComponentId, Flags>,
    comments: HashMap<ComponentId, Flags>,
}

impl TextFlags {
    /// Texts that are special strings (`.Designator` ...) are left out.
    pub(super) fn new(board: &Board) -> Self {
        let mut flags = TextFlags {
            designators: HashMap::new(),
            comments: HashMap::new(),
        };
        for t in board.texts().iter() {
            let Some(component) = t.component else {
                continue;
            };
            let of_role = match t.role {
                TextRole::Designator => &mut flags.designators,
                TextRole::Comment => &mut flags.comments,
                TextRole::Free => continue,
            };
            if !t.text.starts_with('.') {
                of_role.entry(component).or_default().push((t.id, t.hidden));
            }
        }
        flags
    }

    /// The texts of `component` with `role`; none for free texts.
    pub(super) fn of(&self, component: ComponentId, role: TextRole) -> &[(TextId, bool)] {
        let of_role = match role {
            TextRole::Designator => &self.designators,
            TextRole::Comment => &self.comments,
            TextRole::Free => return &[],
        };
        of_role.get(&component).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{mil, BoardBuilder, Layer, Point, Side};

    /// The rule the writer always had: every text of the component with the role that is no special string.
    fn asked_one_by_one(b: &Board, c: ComponentId, role: TextRole) -> Flags {
        b.texts()
            .iter()
            .filter(|t| t.component == Some(c) && t.role == role && !t.text.starts_with('.'))
            .map(|t| (t.id, t.hidden))
            .collect()
    }

    #[test]
    fn one_pass_gives_the_same_texts_as_asking_for_every_component() {
        let mut b = BoardBuilder::new(2, mil(62.0));
        let parts: Vec<ComponentId> = (0..4)
            .map(|i| b.add_component(&format!("R{i}"), "R", Point::ORIGIN, 0.0, Side::Top))
            .collect();
        // Texts of the parts mixed: free texts, special strings, two texts of one role, a part without any.
        let roles = [TextRole::Comment, TextRole::Designator, TextRole::Free];
        for i in 0..36usize {
            let string = if i % 5 == 0 { ".Designator" } else { "text" };
            let layer = Layer::Overlay(Side::Top);
            let id = b.add_text(layer, Point::ORIGIN, mil(60.0), string);
            let t = b.text_mut(id).unwrap();
            t.component = (i % 7 != 0).then(|| parts[i % 3]);
            t.role = roles[(i / 2) % 3];
            t.hidden = i % 4 == 1;
        }
        let b = b.build();
        let flags = TextFlags::new(&b);
        let mut found = 0;
        for c in &parts {
            for role in [TextRole::Designator, TextRole::Comment] {
                assert_eq!(flags.of(*c, role), asked_one_by_one(&b, *c, role));
                found += flags.of(*c, role).len();
            }
        }
        assert!(found > 10, "the board has texts to find: {found}");
        assert!(flags.of(parts[3], TextRole::Designator).is_empty());
    }
}
