//! Finds the components of the document in a compiled schematic.

use tr_conn::{CompiledComponent, Netlist};

use crate::settings::ComponentRef;

/// How a component was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    /// By its link, or by the designator when the document has no link.
    Sure,
    /// By the designator only, although the document has a link: it may be another part.
    LinkLost,
}

/// The component by its link to the schematic, else by its designator.
pub(crate) fn component<'n>(
    netlist: &'n Netlist,
    wanted: &ComponentRef,
) -> Option<(&'n CompiledComponent, Found)> {
    let all = &netlist.components;
    if let Some(key) = &wanted.source_key {
        // Copied sheets may repeat a link: then the designator decides, and without it none of them is the part.
        let linked: Vec<&CompiledComponent> =
            all.iter().filter(|c| c.uid_paths.contains(key)).collect();
        let same = linked.iter().find(|c| c.designator == wanted.designator);
        match (same, &linked[..]) {
            (Some(c), _) | (None, [c]) => return Some((c, Found::Sure)),
            _ => {}
        }
    }
    let found = if wanted.source_key.is_some() {
        Found::LinkLost
    } else {
        Found::Sure
    };
    all.iter()
        .find(|c| c.designator == wanted.designator)
        .map(|c| (c, found))
}
