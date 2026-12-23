//! Which regions go with a component when it is flipped (Q-289).

use crate::board::BoardBuilder;
use crate::ids::{ComponentId, PadId, RegionId};

impl BoardBuilder {
    /// The regions that go with component `c`: owned by it, or with no component index and naming one of its pads
    /// (a custom pad shape as a file may store it, Q-096 / Q-289). Each region once. A region owned by another part
    /// that names a pad of `c` is not included (no double flip when both parts change sides); `remove` does take it.
    pub(crate) fn part_regions(&self, c: ComponentId) -> Vec<RegionId> {
        let b = self.board();
        let pads: Vec<PadId> = b
            .pads()
            .iter()
            .filter(|o| o.component == Some(c))
            .map(|o| o.id)
            .collect();
        b.regions()
            .iter()
            .filter(|o| {
                o.component == Some(c)
                    || (o.component.is_none() && o.pad.is_some_and(|p| pads.contains(&p)))
            })
            .map(|o| o.id)
            .collect()
    }
}
