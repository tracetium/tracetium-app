//! Where the pads and vias of a net are: a grid, so that a look at one place does not go through the whole net.

use super::*;

/// The numbers `insert` was given, per net and grid cell.
#[derive(Default)]
pub(super) struct Spots {
    cells: HashMap<(NetId, i64, i64), Vec<u32>>,
    /// Objects over more than [`BIG`] cells.
    big: HashMap<NetId, Vec<u32>>,
    /// How many objects a net has: their numbers are 0 up to this.
    count: HashMap<NetId, u32>,
}

/// The cells of `bb`; `None` = more than [`BIG`].
fn cells(bb: Rect) -> Option<impl Iterator<Item = (i64, i64)>> {
    let (x0, x1) = (bb.min.x.div_euclid(CELL), bb.max.x.div_euclid(CELL));
    let (y0, y1) = (bb.min.y.div_euclid(CELL), bb.max.y.div_euclid(CELL));
    let count = (x1 - x0 + 1).checked_mul(y1 - y0 + 1);
    count
        .is_some_and(|c| c <= BIG)
        .then(|| (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y))))
}

impl Spots {
    /// Add the next object of `net`: the first has the number 0.
    pub(super) fn add(&mut self, net: NetId, bb: Rect) {
        let count = self.count.entry(net).or_default();
        let number = *count;
        *count += 1;
        let Some(cells) = cells(bb) else {
            self.big.entry(net).or_default().push(number);
            return;
        };
        for (x, y) in cells {
            self.cells.entry((net, x, y)).or_default().push(number);
        }
    }

    /// The numbers of the objects of `net` that may touch `bb`, in the order they were added.
    pub(super) fn near(&self, net: NetId, bb: Rect) -> BTreeSet<usize> {
        let Some(cells) = cells(bb) else {
            let count = self.count.get(&net).copied().unwrap_or(0);
            return (0..count as usize).collect();
        };
        let big = self.big.get(&net).into_iter().flatten();
        cells
            .filter_map(|(x, y)| self.cells.get(&(net, x, y)))
            .flatten()
            .chain(big)
            .map(|n| *n as usize)
            .collect()
    }
}
