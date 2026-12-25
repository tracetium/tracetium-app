//! The block view of a multi-board assembly: every board entry is a block, the connector
//! references of the assembly are ports on the block's left or right edge, a connection is a line. Nothing here
//! draws, reads a file or changes the assembly: [`layout`] turns an [`Assembly`] into rectangles, port places and
//! line ends for the window to draw, and [`port_drop`] says what dropping one port on another does.
//!
//! The view is a second picture of the same document, not a second store. The only thing the file keeps for it is
//! where the user put a block ([`crate::assembly::BoardEntry::block`]); sizes, port sides, port order and line
//! ends are computed here, the same way every time:
//!
//! * Coordinates: internal units, X to the right, Y **down**. A block is [`BLOCK_WIDTH`] wide; its height is
//!   [`HEADER`] plus [`PORT_PITCH`] per port of its fuller side, at least [`MIN_HEIGHT`]. A stored place is the
//!   block's top-left corner, so a block that gets more ports grows down and does not move.
//! * A block without a stored place gets an automatic one: one row with the top at Y 0, in designator order, the
//!   first at X 0 – or [`BLOCK_GAP`] right of the right-most placed block – and [`BLOCK_GAP`] between blocks.
//! * With more than [`ROW_LIMIT`] boards and no stored place at all the blocks stand in columns around the board that
//!   is joined to most others: its neighbours left and right of it, their neighbours further out, so no line runs
//!   behind the middle block. Boards joined to each other apart from the middle one stay on one side; a column is in
//!   the order of the ports it is joined to. Boards without a connection to the rest follow to the right.
//! * A port with a direct connection faces the block of its mate (the first direct connection in ID order; a mate
//!   on the same block or exactly above / below → right), else the block at another end of its harness entry. A port
//!   without either faces the mean centre of the other blocks (no other block → right). Ports of one side are in
//!   designator order.
//! * A direct connection is a line from port to port; a harness connection is a line from its port to a stub
//!   [`STUB`] further out on the port's side.
//! * A harness entry ([`crate::assembly_harness`]) is a [`Cable`]: a line from every port it is plugged into to one
//!   point. For the arrangement it joins the boards at its ends as direct connections do.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};

use crate::assembly::{pin_order, Assembly, BoardEntry, ConnectionKind, ConnectorRef};
use crate::assembly_harness::HarnessUse;
use crate::our_id::OurId;
use crate::units::{Coord, UNITS_PER_MIL};

/// The grid block places are snapped to: 2.54 mm.
pub const GRID: Coord = 100 * UNITS_PER_MIL;
/// Width of every block.
pub const BLOCK_WIDTH: Coord = 12 * GRID;
/// Height of the title part of a block, above its first port.
pub const HEADER: Coord = 2 * GRID;
/// Distance between two ports of one side.
pub const PORT_PITCH: Coord = 2 * GRID;
/// The height of a block with up to two ports on its fuller side.
pub const MIN_HEIGHT: Coord = 6 * GRID;
/// Free space between two automatically placed blocks.
pub const BLOCK_GAP: Coord = 8 * GRID;
/// Free space between two blocks of one column of the automatic arrangement.
pub const COLUMN_GAP: Coord = 4 * GRID;
/// Up to this many boards without stored places stand in one row, more are arranged around the most joined board.
pub const ROW_LIMIT: usize = 3;
/// Length of the line from a port to the stub of its harness connection.
pub const STUB: Coord = 4 * GRID;

/// `v` moved to the nearest multiple of [`GRID`] (a value half-way goes up).
pub fn snap(v: Coord) -> Coord {
    v.saturating_add(GRID / 2).div_euclid(GRID) * GRID
}

/// The edge of its block a port sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// One connector reference as drawn on its block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// The connector reference (`con_…`).
    pub connector: OurId,
    /// The connector's designator on its board (the port's label).
    pub designator: String,
    pub side: Side,
    /// Where lines end: the point on the block's edge.
    pub at: [Coord; 2],
    /// The connector is an end of at least one connection (direct or harness).
    pub connected: bool,
}

/// One board entry as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The board entry (`brd_…`).
    pub board: OurId,
    pub designator: String,
    /// Top-left corner.
    pub at: [Coord; 2],
    /// Width and height.
    pub size: [Coord; 2],
    /// `true` = the place is the stored one; `false` = the automatic place (nothing stored yet).
    pub placed: bool,
    /// Left side top to bottom, then right side top to bottom.
    pub ports: Vec<Port>,
}

impl Block {
    /// The point lies in the block (edges included).
    pub fn contains(&self, p: [Coord; 2]) -> bool {
        (0..2).all(|i| p[i] >= self.at[i] && p[i] <= self.at[i].saturating_add(self.size[i]))
    }
}

/// One connection as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The connection (`cnx_…`).
    pub connection: OurId,
    pub kind: ConnectionKind,
    /// Port of end A and the side it leaves its block on.
    pub from: [Coord; 2],
    pub from_side: Side,
    /// Port of end B (direct), or the stub's end (harness).
    pub to: [Coord; 2],
    /// Side of end B's port; `None` for the stub of a harness connection.
    pub to_side: Option<Side>,
}

/// One harness entry as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cable {
    /// The harness entry (`hin_…`).
    pub harness: OurId,
    /// The ports it is plugged into, with the side they leave their blocks on.
    pub ends: Vec<([Coord; 2], Side)>,
    /// The point the lines of the ends meet in. One end: [`STUB`] out on its side.
    pub hub: [Coord; 2],
}

/// What [`layout`] returns: the blocks in designator order, the lines in connection ID order and the cables in the
/// ID order of the harness entries (those plugged into nothing left out).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlockView {
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    pub cables: Vec<Cable>,
}

impl BlockView {
    pub fn block(&self, board: OurId) -> Option<&Block> {
        self.blocks.iter().find(|b| b.board == board)
    }

    /// The port of a connector reference, with its block.
    pub fn port(&self, connector: OurId) -> Option<(&Block, &Port)> {
        self.blocks.iter().find_map(|b| {
            b.ports
                .iter()
                .find(|p| p.connector == connector)
                .map(|p| (b, p))
        })
    }

    pub fn link(&self, connection: OurId) -> Option<&Link> {
        self.links.iter().find(|l| l.connection == connection)
    }

    /// The smallest rectangle (min corner, max corner) holding every block and every line end; `None` for an
    /// assembly without boards.
    pub fn bounds(&self) -> Option<([Coord; 2], [Coord; 2])> {
        let corners = self
            .blocks
            .iter()
            .flat_map(|b| {
                [
                    b.at,
                    [
                        b.at[0].saturating_add(b.size[0]),
                        b.at[1].saturating_add(b.size[1]),
                    ],
                ]
            })
            .chain(self.links.iter().map(|l| l.to))
            .chain(self.cables.iter().map(|c| c.hub));
        corners.fold(None, |acc, p| match acc {
            None => Some((p, p)),
            Some((lo, hi)) => Some((
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )),
        })
    }
}

/// The connectors that are joined to each other, each pair once: direct connections in ID order, then the ends of the
/// harness entries.
fn joined_connectors(asm: &Assembly) -> Vec<(&ConnectorRef, &ConnectorRef)> {
    let direct = asm
        .connections()
        .filter(|n| n.kind() == ConnectionKind::Direct)
        .filter_map(|n| Some((n.a(), n.b()?)));
    let cables = asm.harnesses().flat_map(|h| {
        // every end with the first one is enough to say which boards the cable holds together
        let mut ends = h.ends().values().copied();
        let first = ends.next();
        ends.filter_map(move |e| Some((first?, e)))
    });
    direct
        .chain(cables)
        .filter_map(|(a, b)| Some((asm.connector(a)?, asm.connector(b)?)))
        .collect()
}

/// The automatic arrangement: the columns from left to right, each with its boards from top to bottom. Boards that
/// neither a direct connection nor a harness joins to the rest follow in columns of their own.
fn columns(asm: &Assembly, boards: &[&BoardEntry]) -> Vec<Vec<OurId>> {
    // the boards each board is joined to, in the order of its own ports
    let mut mates: BTreeMap<OurId, Vec<&ConnectorRef>> = BTreeMap::new();
    for (a, b) in joined_connectors(asm) {
        if a.board() != b.board() {
            mates.entry(a.id()).or_default().push(b);
            mates.entry(b.id()).or_default().push(a);
        }
    }
    let mut ports: Vec<&ConnectorRef> = asm.connectors().collect();
    ports.sort_by(|x, y| pin_order(&x.designator, &y.designator).then_with(|| x.id().cmp(&y.id())));
    let mut joined: BTreeMap<OurId, Vec<OurId>> = BTreeMap::new();
    for port in ports {
        for mate in mates.get(&port.id()).into_iter().flatten() {
            let list = joined.entry(port.board()).or_default();
            if !list.contains(&mate.board()) {
                list.push(mate.board());
            }
        }
    }
    let count = |id: OurId| joined.get(&id).map_or(0, Vec::len);
    // the boards reached from `starts` without passing a board of `seen`, with their distance, nearest first
    let reach = |starts: &[OurId], seen: &mut BTreeSet<OurId>| -> Vec<(OurId, usize)> {
        let mut out: Vec<(OurId, usize)> = Vec::new();
        for s in starts {
            if seen.insert(*s) {
                out.push((*s, 0));
            }
        }
        let mut i = 0;
        while let Some(&(id, far)) = out.get(i) {
            for next in joined.get(&id).into_iter().flatten() {
                if seen.insert(*next) {
                    out.push((*next, far + 1));
                }
            }
            i += 1;
        }
        out
    };

    let mut done: BTreeSet<OurId> = BTreeSet::new();
    let mut out: Vec<Vec<OurId>> = Vec::new();
    for b in boards {
        if done.contains(&b.id()) {
            continue;
        }
        let part: BTreeSet<OurId> = reach(&[b.id()], &mut done.clone())
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let mut middle = b.id();
        for other in boards.iter().map(|b| b.id()).filter(|id| part.contains(id)) {
            if count(other) > count(middle) {
                middle = other;
            }
        }
        done.insert(middle);
        // the groups that hang together without the middle board, the largest first; each goes to the side with
        // fewer boards
        let near = joined.get(&middle).cloned().unwrap_or_default();
        let mut groups: Vec<Vec<OurId>> = Vec::new();
        for n in &near {
            let group = reach(&[*n], &mut done);
            if !group.is_empty() {
                groups.push(group.into_iter().map(|(id, _)| id).collect());
            }
        }
        groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
        let mut sides: [BTreeSet<OurId>; 2] = Default::default();
        for g in groups {
            let side = usize::from(sides[0].len() >= sides[1].len());
            sides[side].extend(g);
        }
        let [left, right] = sides.map(|side| {
            let starts: Vec<OurId> = near.iter().copied().filter(|n| side.contains(n)).collect();
            let mut cols: Vec<Vec<OurId>> = Vec::new();
            for (id, far) in reach(&starts, &mut BTreeSet::from([middle])) {
                if cols.len() <= far {
                    cols.push(Vec::new());
                }
                cols[far].push(id);
            }
            cols
        });
        out.extend(left.into_iter().rev());
        out.push(vec![middle]);
        out.extend(right);
    }
    out
}

/// The block view of `asm` (module text). Pure and total: the same assembly always gives the same view.
pub fn layout(asm: &Assembly) -> BlockView {
    let mut boards: Vec<&BoardEntry> = asm.boards().collect();
    boards
        .sort_by(|a, b| pin_order(&a.designator, &b.designator).then_with(|| a.id().cmp(&b.id())));

    // where every block is: the stored place, else the next free place of the automatic row
    let step = BLOCK_WIDTH + BLOCK_GAP;
    let mut next = boards
        .iter()
        .filter_map(|b| b.block)
        .map(|at| at[0].saturating_add(step))
        .max()
        .unwrap_or(0);
    let mut place: BTreeMap<OurId, ([Coord; 2], bool)> = BTreeMap::new();
    let columns = if boards.len() > ROW_LIMIT && boards.iter().all(|b| b.block.is_none()) {
        columns(asm, &boards)
    } else {
        Vec::new()
    };
    for column in &columns {
        // the Y follows once the heights are known
        for id in column {
            place.insert(*id, ([next, 0], false));
        }
        next = next.saturating_add(step);
    }
    for b in boards.iter().filter(|_| columns.is_empty()) {
        match b.block {
            Some(at) => {
                place.insert(b.id(), (at, true));
            }
            None => {
                place.insert(b.id(), ([next, 0], false));
                next = next.saturating_add(step);
            }
        }
    }
    let centre = |board: OurId| -> i128 {
        place
            .get(&board)
            .map_or(0, |(at, _)| at[0] as i128 + (BLOCK_WIDTH / 2) as i128)
    };
    let centres: i128 = boards.iter().map(|b| centre(b.id())).sum();
    let others = boards.len() as i128 - 1;

    // the ends of connections: who has any, and the mate through the first direct connection or harness
    let mut connected: BTreeSet<OurId> = BTreeSet::new();
    let mut mate: BTreeMap<OurId, OurId> = BTreeMap::new();
    for n in asm.connections() {
        connected.insert(n.a());
        if let Some(b) = n.b() {
            connected.insert(b);
        }
    }
    for h in asm.harnesses() {
        connected.extend(h.ends().values());
    }
    for (a, b) in joined_connectors(asm) {
        mate.entry(a.id()).or_insert(b.id());
        mate.entry(b.id()).or_insert(a.id());
    }
    let side_of = |c: &ConnectorRef| -> Side {
        let own = centre(c.board());
        let faces_right = match mate.get(&c.id()).and_then(|m| asm.connector(*m)) {
            Some(m) => centre(m.board()) >= own,
            None => others <= 0 || own * others <= centres - own,
        };
        if faces_right {
            Side::Right
        } else {
            Side::Left
        }
    };

    let mut by_board: BTreeMap<OurId, Vec<&ConnectorRef>> = BTreeMap::new();
    for c in asm.connectors() {
        by_board.entry(c.board()).or_default().push(c);
    }

    let height = |board: OurId| -> Coord {
        let ports = by_board.get(&board).map_or(&[][..], Vec::as_slice);
        let right = ports.iter().filter(|c| side_of(c) == Side::Right).count();
        let rows = right.max(ports.len() - right) as Coord;
        MIN_HEIGHT.max(HEADER.saturating_add(rows.saturating_mul(PORT_PITCH)))
    };
    let heights: BTreeMap<OurId, Coord> = boards.iter().map(|b| (b.id(), height(b.id()))).collect();
    // every column is centred on the tallest one
    let tall = |column: &[OurId]| -> Coord {
        let blocks: Coord = column.iter().map(|id| heights[id] + COLUMN_GAP).sum();
        blocks - COLUMN_GAP
    };
    let tallest = columns.iter().map(|c| tall(c)).max().unwrap_or(0);
    let mut tops: BTreeMap<OurId, Coord> = BTreeMap::new();
    if columns.iter().any(|c| c.len() > 1) {
        for column in &columns {
            let mut y = snap((tallest - tall(column)) / 2);
            for id in column {
                tops.insert(*id, y);
                y += heights[id] + COLUMN_GAP;
            }
        }
    }

    let mut view = BlockView::default();
    let mut anchors: BTreeMap<OurId, ([Coord; 2], Side)> = BTreeMap::new();
    for b in &boards {
        let (mut at, placed) = place[&b.id()];
        if let Some(y) = tops.get(&b.id()) {
            at[1] = *y;
        }
        let mut connectors = by_board.remove(&b.id()).unwrap_or_default();
        connectors.sort_by(|x, y| {
            pin_order(&x.designator, &y.designator).then_with(|| x.id().cmp(&y.id()))
        });
        let mut ports = Vec::with_capacity(connectors.len());
        let mut rows = [0 as Coord; 2];
        for side in [Side::Left, Side::Right] {
            for c in connectors.iter().filter(|c| side_of(c) == side) {
                let row = &mut rows[side as usize];
                let x = match side {
                    Side::Left => at[0],
                    Side::Right => at[0].saturating_add(BLOCK_WIDTH),
                };
                let y = at[1]
                    .saturating_add(HEADER + PORT_PITCH / 2)
                    .saturating_add(row.saturating_mul(PORT_PITCH));
                *row += 1;
                anchors.insert(c.id(), ([x, y], side));
                ports.push(Port {
                    connector: c.id(),
                    designator: c.designator.clone(),
                    side,
                    at: [x, y],
                    connected: connected.contains(&c.id()),
                });
            }
        }
        view.blocks.push(Block {
            board: b.id(),
            designator: b.designator.clone(),
            at,
            size: [BLOCK_WIDTH, heights[&b.id()]],
            placed,
            ports,
        });
    }

    for n in asm.connections() {
        let Some(&(from, from_side)) = anchors.get(&n.a()) else {
            continue;
        };
        let (to, to_side) = match n.b().and_then(|b| anchors.get(&b)) {
            Some(&(to, side)) => (to, Some(side)),
            None if n.b().is_some() => continue,
            None => {
                let x = from[0].saturating_add(out_of(from_side, STUB));
                ([x, from[1]], None)
            }
        };
        view.links.push(Link {
            connection: n.id(),
            kind: n.kind(),
            from,
            from_side,
            to,
            to_side,
        });
    }
    for h in asm.harnesses() {
        let ends: Vec<([Coord; 2], Side)> = h
            .ends()
            .values()
            .filter_map(|c| anchors.get(c).copied())
            .collect();
        let hub = match ends.as_slice() {
            [] => continue,
            [(at, side)] => [at[0].saturating_add(out_of(*side, STUB)), at[1]],
            _ => [0, 1].map(|i| {
                let sum: i128 = ends
                    .iter()
                    .map(|(at, side)| {
                        let lead = if i == 0 { out_of(*side, 2 * GRID) } else { 0 };
                        i128::from(at[i]) + i128::from(lead)
                    })
                    .sum();
                // the mean of values of that type is one
                Coord::try_from(sum / ends.len() as i128).unwrap_or(0)
            }),
        };
        view.cables.push(Cable {
            harness: h.id(),
            ends,
            hub,
        });
    }
    view
}

/// `length` away from a block on its `side`.
fn out_of(side: Side, length: Coord) -> Coord {
    match side {
        Side::Left => -length,
        Side::Right => length,
    }
}

/// What dropping the port of connector reference `from` on the port of `onto` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortDrop {
    /// The same port, or a port that is not in the assembly: nothing happens and nothing is said.
    Nothing,
    /// Not allowed; the sentence says why (shown in the status bar).
    Refused(String),
    /// The two connectors are joined with Connect Direct.
    Connect,
}

/// The rule of a port dropped on a port. A drop is stricter than the menu command Connect Direct: it never makes
/// what the assembly check would report – both ports must be free of a direct connection and of harnesses, and on
/// different board entries. The connection itself is made by the caller with the ordinary Connect Direct.
pub fn port_drop(asm: &Assembly, from: OurId, onto: OurId) -> PortDrop {
    if from == onto {
        return PortDrop::Nothing;
    }
    let (Some(a), Some(b)) = (asm.connector(from), asm.connector(onto)) else {
        return PortDrop::Nothing;
    };
    if a.board() == b.board() {
        return PortDrop::Refused(format!(
            "{} and {} are on the same board – use Assembly › Connect Direct",
            end_name(asm, from),
            end_name(asm, onto)
        ));
    }
    for end in [onto, from] {
        let direct = asm.connections().find_map(|n| {
            let other = match n.b() {
                Some(b) if n.a() == end => b,
                Some(b) if b == end => n.a(),
                _ => return None,
            };
            (n.kind() == ConnectionKind::Direct).then_some(other)
        });
        if let Some(other) = direct {
            return PortDrop::Refused(format!(
                "{} is already connected to {}",
                end_name(asm, end),
                end_name(asm, other)
            ));
        }
        if let Some(h) = harness_in(asm, end) {
            return PortDrop::Refused(format!(
                "harness {} is plugged into {}",
                h.designator,
                end_name(asm, end)
            ));
        }
    }
    PortDrop::Connect
}

/// The first harness entry with an end in `connector`.
pub fn harness_in(asm: &Assembly, connector: OurId) -> Option<&HarnessUse> {
    asm.harnesses()
        .find(|h| h.ends().values().any(|c| *c == connector))
}

/// `<board designator>:<connector designator>`.
fn end_name(asm: &Assembly, connector: OurId) -> String {
    let Some(c) = asm.connector(connector) else {
        return connector.to_string();
    };
    match asm.board(c.board()) {
        Some(b) => format!("{}:{}", b.designator, c.designator),
        None => c.designator.clone(),
    }
}
