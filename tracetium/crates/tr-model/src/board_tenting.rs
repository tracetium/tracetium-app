//! What pads and vias take from the SolderMaskExpansion rules when the rules or the pads change (a child module of
//! `board`, G23 split).

use super::*;

impl BoardBuilder {
    /// Re-derive what primitives take from the SolderMaskExpansion rules after the rules changed (since 0.25.0):
    /// the tenting of every via whose mask follows the rules ([`Board::via_tenting_by_rule`]) and the opening of
    /// every pad whose mask follows the rules ([`Board::pad_tented_by_rule`]: tented = no opening, else the rule's
    /// opening again). The file readers bake both into the primitives when a board is read, so an edit of the mask
    /// rules (value of the tenting keys, scope, priority, enabled, a new or removed rule) must be followed by this
    /// call – a saved file re-reads exactly as the board then is. Returns how many primitives changed.
    pub fn refresh_rule_tenting(&mut self) -> usize {
        let mut changed = 0;
        let vias: Vec<(ViaId, (bool, bool))> = self
            .b
            .vias
            .iter()
            .filter(|v| v.solder_mask == Expansion::FromRules)
            .map(|v| (v.id, self.b.via_tenting_by_rule(v)))
            .filter(|(id, t)| {
                self.b
                    .via(*id)
                    .is_some_and(|v| (v.tented_top, v.tented_bottom) != *t)
            })
            .collect();
        for (id, (top, bottom)) in vias {
            if let Some(v) = self.via_mut(id) {
                v.tented_top = top;
                v.tented_bottom = bottom;
                changed += 1;
            }
        }
        let pads: Vec<PadId> = self.b.pads.iter().map(|p| p.id).collect();
        changed + self.refresh_rule_tenting_of_pads(&pads)
    }
    /// [`Self::refresh_rule_tenting`] for the pads `ids` only: a "from rule" pad (a closed one included) takes the
    /// opening or tenting the rule gives its place now – e.g. pads a paste added or took to the other side. Other
    /// pads are left alone. Returns how many pads changed.
    pub fn refresh_rule_tenting_of_pads(&mut self, ids: &[PadId]) -> usize {
        let mut changed = 0;
        let pads: Vec<(PadId, bool)> = ids
            .iter()
            .filter_map(|id| self.b.pads.get(*id))
            .filter(|p| {
                p.solder_mask == Expansion::FromRules
                    || p.solder_mask == Expansion::None && self.b.rule_tented_pads.contains(&p.id)
            })
            .map(|p| (p.id, self.b.pad_tented_by_rule(p)))
            .collect();
        for (id, tented) in pads {
            let was = self.b.rule_tented_pads.contains(&id);
            if tented == was {
                continue;
            }
            if let Some(p) = self.pad_mut(id) {
                p.solder_mask = if tented {
                    Expansion::None
                } else {
                    Expansion::FromRules
                };
                changed += 1;
            }
            if tented {
                self.b.rule_tented_pads.insert(id);
            } else {
                self.b.rule_tented_pads.remove(&id);
            }
        }
        changed
    }
}
