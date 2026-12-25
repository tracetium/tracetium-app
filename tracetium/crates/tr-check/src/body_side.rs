//! 3D bodies that the file puts on the other side of the board than their component (Q-493).
//!
//! RefEDA draws, exports and checks a body on the side its record names (`BODYPROJECTION`), whatever side the
//! component is on, and it neither repairs nor reports a value that does not fit (measured). Boards saved by an
//! earlier version of Tracetium have it on components of the bottom side. A body may also be put there on purpose,
//! so this is a warning and nothing is changed without being asked.

use crate::batch::Ctx;
use crate::violation::{Severity, Violation, ViolationKind};
use tr_model::Side;

/// One warning per component with such a body.
pub(crate) fn other_side(c: &Ctx) -> Vec<Violation> {
    let wrong: std::collections::BTreeSet<_> = (c.board.bodies().iter())
        .filter(|x| x.on_other_side())
        .filter_map(|x| x.component)
        .collect();
    let parts = wrong.into_iter().filter_map(|id| c.board.component(id));
    parts
        .map(|x| {
            let id = tr_model::ObjectId::from(x.id).0;
            let (at, body) = match x.side {
                Side::Top => ("top", "bottom"),
                Side::Bottom => ("bottom", "top"),
            };
            let message = format!(
                "{} is on the {at} side, the board file puts its 3D body on the {body} side – Tools › Component Placement › 3D Bodies to Component Side… changes it",
                c.text(id)
            );
            let mut v = c.violation(
                None,
                ViolationKind::BodySide,
                None,
                &[id],
                None,
                None,
                x.position,
                Vec::new(),
                message,
            );
            v.severity = Severity::Warning;
            v
        })
        .collect()
}
