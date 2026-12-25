//! Where a pad or via of a PcbDoc tells that it is a test point (measured in the reference tool 26.10.1): two bits of the
//! head flags for the test of the bare board, and a byte for each side for the test of the fitted board.

use tr_model::TestPoints;

const TOP: u16 = 0x0080;
const BOTTOM: u16 = 0x0100;

/// The byte of the top side for assembly, counted from the layer byte; the bottom side follows it.
#[derive(Clone, Copy)]
pub(crate) struct Place(usize);

/// In the geometry block of a pad.
pub(crate) const PAD: Place = Place(118);
/// In the record of a via.
pub(crate) const VIA: Place = Place(207);

fn head_flags(g: &[u8]) -> u16 {
    let at = |i: usize| g.get(i).copied().unwrap_or(0);
    u16::from_le_bytes([at(1), at(2)])
}

impl Place {
    /// A record too short for the assembly bytes has none.
    pub(crate) fn read(self, g: &[u8]) -> TestPoints {
        let flags = head_flags(g);
        TestPoints {
            top: flags & TOP != 0,
            bottom: flags & BOTTOM != 0,
            assembly_top: g.get(self.0) == Some(&1),
            assembly_bottom: g.get(self.0 + 1) == Some(&1),
        }
    }

    /// Give a new pad or via its own test points, not those of the record it is copied from.
    pub(crate) fn write(self, g: &mut [u8], t: TestPoints) -> crate::Result<()> {
        if g.len() > self.0 + 1 {
            g[self.0] = u8::from(t.assembly_top);
            g[self.0 + 1] = u8::from(t.assembly_bottom);
        } else if t.assembly_top || t.assembly_bottom {
            return Err(crate::Error::Format(
                "a new assembly test point needs a pad or via of the same kind in the file".into(),
            ));
        }
        let mut flags = head_flags(g) & !(TOP | BOTTOM);
        if t.top {
            flags |= TOP;
        }
        if t.bottom {
            flags |= BOTTOM;
        }
        match g.get_mut(1..3) {
            Some(head) => head.copy_from_slice(&flags.to_le_bytes()),
            None => return Err(crate::Error::Format("pad or via record too short".into())),
        }
        Ok(())
    }

    /// The pad or via of a flipped component: the sides change places.
    pub(crate) fn flip(self, g: &mut [u8]) {
        let flags = head_flags(g);
        if (flags & TOP != 0) != (flags & BOTTOM != 0) {
            if let Some(head) = g.get_mut(1..3) {
                head.copy_from_slice(&(flags ^ (TOP | BOTTOM)).to_le_bytes());
            }
        }
        if g.len() > self.0 + 1 {
            g.swap(self.0, self.0 + 1);
        }
    }
}
