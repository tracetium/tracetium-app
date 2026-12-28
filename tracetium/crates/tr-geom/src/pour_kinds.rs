//! Object kind of poured copper in the per-kind clearance tables ([`ModelClearance`]).
use crate::board::{Kind, Obj};
use crate::model::{kind_code, ModelClearance, POUR};

impl ModelClearance {
    /// The regions with an id of `first` or above are the pieces of poured copper of a view that shows pours as
    /// regions: the per-kind tables take them as "Poly" (Q-439); scopes still see a region.
    pub fn pour_pieces_from(&mut self, first: u64) {
        self.pour_from = first;
    }

    #[inline]
    pub(crate) fn table_kind(&self, o: &Obj) -> u8 {
        if o.kind == Kind::Region && o.id >= self.pour_from {
            return POUR;
        }
        kind_code(o)
    }
}
