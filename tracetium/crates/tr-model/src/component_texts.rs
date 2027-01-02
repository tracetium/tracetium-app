//! The designator and comment strings a component of a board file needs. A PcbDoc names a component by its designator
//! string: RefEDA gives a component without one a hidden string "Designator1" at (0, 0), and the component's own name is
//! lost with the next save there (Q-137, measured).
use crate::board::BoardBuilder;
use crate::ids::ComponentId;
use crate::pcb::{Text, TextRole};
use crate::units::{file_len, mil, Point};
use crate::{Layer, Side};

impl Text {
    /// The designator or comment string of a component. A footprint's special strings (`.Designator`, `.Comment`) are
    /// free strings of the footprint and do not count.
    pub fn is_component_string(&self) -> bool {
        self.component.is_some() && self.role != TextRole::Free && !self.text.starts_with('.')
    }
}

impl BoardBuilder {
    /// Give component `c` the designator and comment strings it does not have: hidden, at the component's position.
    pub fn complete_component_texts(&mut self, c: ComponentId) {
        let Some(comp) = self.board().component(c).cloned() else {
            return;
        };
        let has = |role: TextRole| {
            self.board()
                .texts()
                .iter()
                .any(|t| t.component == Some(c) && t.role == role && t.is_component_string())
        };
        let (designator, comment) = (has(TextRole::Designator), has(TextRole::Comment));
        let at = Point::new(file_len(comp.position.x), file_len(comp.position.y));
        let mut add = |role: TextRole, text: &str| {
            let t = self.add_text(Layer::Overlay(comp.side), at, mil(60.0), text);
            if let Some(x) = self.text_mut(t) {
                x.stroke_width = mil(10.0);
                x.mirrored = comp.side == Side::Bottom;
                x.component = Some(c);
                x.role = role;
                x.hidden = true;
            }
        };
        if !designator && !comp.designator.is_empty() {
            add(TextRole::Designator, &comp.designator);
        }
        if !comment {
            // a component without a comment has a blank one in the file, as one placed by an update
            let blank = comp.comment.is_empty();
            add(TextRole::Comment, if blank { " " } else { &comp.comment });
            if let Some(x) = self.component_mut(c).filter(|_| blank) {
                x.comment = " ".into();
            }
        }
    }
}
