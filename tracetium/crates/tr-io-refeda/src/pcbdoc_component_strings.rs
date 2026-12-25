//! PcbDoc reader: what a component record says about the designator and comment strings of the component. A child
//! module of `pcbdoc` (G23 split).
use super::Props;
use tr_model::auto_text::AutoPlace;
use tr_model::{Text, TextRole};

/// The designator and the comment, in this order.
#[derive(Debug, Clone, Copy)]
pub(super) struct ComponentStrings {
    /// `NAMEON` / `COMMENTON`
    shown: [bool; 2],
    /// `NAMEAUTOPOSITION` / `COMMENTAUTOPOSITION`
    auto: [Option<AutoPlace>; 2],
}

impl Default for ComponentStrings {
    fn default() -> Self {
        Self {
            shown: [true; 2],
            auto: [None; 2],
        }
    }
}

impl ComponentStrings {
    pub(super) fn of(p: &Props) -> Self {
        let shown = |k| {
            p.get(k)
                .is_none_or(|v: &str| !v.eq_ignore_ascii_case("FALSE"))
        };
        let auto = |k| p.get_i64(k).and_then(AutoPlace::from_code);
        Self {
            shown: ["NAMEON", "COMMENTON"].map(shown),
            auto: ["NAMEAUTOPOSITION", "COMMENTAUTOPOSITION"].map(auto),
        }
    }

    pub(super) fn hide(&self, designator: bool, comment: bool) -> bool {
        (designator && !self.shown[0]) || (comment && !self.shown[1])
    }

    /// The automatic place of string `t` of the component.
    pub(super) fn auto_place(&self, t: &Text) -> Option<AutoPlace> {
        match t.role {
            _ if !t.is_component_string() => None,
            TextRole::Designator => self.auto[0],
            TextRole::Comment => self.auto[1],
            TextRole::Free => None,
        }
    }
}
