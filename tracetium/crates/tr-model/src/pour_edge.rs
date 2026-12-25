//! Whether polygon pours stop at the edge of the board without a rule for it (QUEUE Q-456).
//!
//! Licence: MIT OR Apache-2.0.

use crate::{Board, BoardBuilder};

impl Board {
    /// A pour goes on past the board outline where no `BoardOutlineClearance` rule above 0 applies to it, and keeps
    /// the clearance rule from board cut-outs: RefEDA, measured on poured boards. The reader of its files sets this.
    /// Otherwise (KiCad boards, boards made in memory) a pour always ends at the outline.
    pub fn pours_pass_edge(&self) -> bool {
        self.pours_pass_edge
    }
}

impl BoardBuilder {
    /// Set [`Board::pours_pass_edge`].
    pub fn pours_pass_edge(&mut self, on: bool) -> &mut Self {
        self.b.pours_pass_edge = on;
        self
    }
}
