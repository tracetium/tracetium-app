//! The block view of an assembly: places, sizes, port sides, lines and
//! the rule of a port dropped on a port.

use tr_model::assembly::{Assembly, ConnectionKind};
use tr_model::assembly_harness::HarnessUse;
use tr_model::assembly_view::{
    layout, port_drop, snap, PortDrop, Side, BLOCK_GAP, BLOCK_WIDTH, GRID, HEADER, MIN_HEIGHT,
    PORT_PITCH, STUB,
};
use tr_model::our_id::{self, IdKind, OurId, SeededIds};

const STEP: i64 = BLOCK_WIDTH + BLOCK_GAP;

struct Sample {
    asm: Assembly,
    ids: SeededIds,
    boards: Vec<OurId>,
}

/// `n` board entries MB1 … MBn, nothing else.
fn boards(n: usize) -> Sample {
    let mut ids = SeededIds::new(4215);
    let mut asm = Assembly::new("Rack", &mut ids).unwrap();
    let boards = (0..n)
        .map(|i| {
            asm.add_board(&mut ids, &format!("b{i}/B.kicad_pro"), "B.kicad_pcb")
                .unwrap()
        })
        .collect();
    Sample { asm, ids, boards }
}

impl Sample {
    fn connector(&mut self, board: usize, designator: &str) -> OurId {
        self.asm
            .add_connector(
                &mut self.ids,
                self.boards[board],
                designator,
                None,
                &["1", "2"],
            )
            .unwrap()
    }

    fn direct(&mut self, a: OurId, b: OurId) -> OurId {
        self.asm.connect_direct(&mut self.ids, a, b).unwrap()
    }

    fn place(&mut self, board: usize, at: [i64; 2]) {
        self.asm.board_mut(self.boards[board]).unwrap().block = Some(at);
    }
}

#[test]
fn the_constants_are_on_the_grid() {
    assert_eq!(GRID, 254_000_000); // 2.54 mm in units of 10 pm
    for v in [
        BLOCK_WIDTH,
        HEADER,
        PORT_PITCH,
        MIN_HEIGHT,
        BLOCK_GAP,
        STUB,
        PORT_PITCH / 2,
    ] {
        assert_eq!(v % GRID, 0);
        assert!(v > 0);
    }
}

#[test]
fn snap_goes_to_the_nearest_grid_point_and_half_way_up() {
    assert_eq!(snap(0), 0);
    assert_eq!(snap(GRID / 2 - 1), 0);
    assert_eq!(snap(GRID / 2), GRID);
    assert_eq!(snap(-GRID / 2), 0);
    assert_eq!(snap(-GRID / 2 - 1), -GRID);
    assert_eq!(snap(7 * GRID + 5), 7 * GRID);
    assert_eq!(snap(-3 * GRID - 5), -3 * GRID);
    // no overflow at the ends of the number range
    let _ = (snap(i64::MAX), snap(i64::MIN));
}

#[test]
fn an_empty_assembly_has_an_empty_view() {
    let s = boards(0);
    let view = layout(&s.asm);
    assert!(view.blocks.is_empty() && view.links.is_empty());
    assert_eq!(view.bounds(), None);
}

#[test]
fn unplaced_blocks_stand_in_a_row_in_designator_order() {
    // twelve boards: MB10 comes after MB9, not after MB1
    let s = boards(12);
    let view = layout(&s.asm);
    let names: Vec<&str> = view.blocks.iter().map(|b| b.designator.as_str()).collect();
    assert_eq!(
        names,
        ["MB1", "MB2", "MB3", "MB4", "MB5", "MB6", "MB7", "MB8", "MB9", "MB10", "MB11", "MB12"]
    );
    for (i, b) in view.blocks.iter().enumerate() {
        assert_eq!(b.at, [i as i64 * STEP, 0], "{}", b.designator);
        assert_eq!(b.size, [BLOCK_WIDTH, MIN_HEIGHT]);
        assert!(!b.placed);
        assert!(b.ports.is_empty());
        assert_eq!(view.block(b.board), Some(b));
    }
    assert_eq!(
        view.bounds(),
        Some(([0, 0], [11 * STEP + BLOCK_WIDTH, MIN_HEIGHT]))
    );
    // the same assembly gives the same view
    assert_eq!(layout(&s.asm), view);
}

#[test]
fn a_placed_block_stays_and_the_unplaced_ones_go_right_of_it() {
    let mut s = boards(3);
    s.place(1, [-5 * GRID, 40 * GRID]);
    let view = layout(&s.asm);
    let at = |i: usize| view.block(s.boards[i]).unwrap().at;
    let placed = |i: usize| view.block(s.boards[i]).unwrap().placed;
    assert_eq!(at(1), [-5 * GRID, 40 * GRID]);
    assert_eq!((placed(0), placed(1), placed(2)), (false, true, false));
    // right of the placed block, one gap away, top at 0
    assert_eq!(at(0), [-5 * GRID + STEP, 0]);
    assert_eq!(at(2), [-5 * GRID + 2 * STEP, 0]);
    // the right-most placed block counts
    s.place(0, [100 * GRID, 0]);
    let view = layout(&s.asm);
    assert_eq!(view.block(s.boards[2]).unwrap().at, [100 * GRID + STEP, 0]);
    // all placed: nothing automatic, any integer place is kept as stored
    s.place(2, [7, -9]);
    let view = layout(&s.asm);
    assert!(view.blocks.iter().all(|b| b.placed));
    assert_eq!(view.block(s.boards[2]).unwrap().at, [7, -9]);
}

#[test]
fn every_connector_reference_is_a_port_connected_or_not() {
    let mut s = boards(2);
    let j1 = s.connector(0, "J1");
    let j2 = s.connector(0, "J2");
    let p1 = s.connector(1, "P1");
    let p2 = s.connector(1, "P2");
    let x = s.direct(j1, p1);
    let view = layout(&s.asm);
    // MB1 is left of MB2: its ports are on its right edge, MB2's on its left edge – also the unconnected ones
    let (b1, b2) = (&view.blocks[0], &view.blocks[1]);
    let ports = |b: &tr_model::assembly_view::Block| -> Vec<(String, Side, bool)> {
        b.ports
            .iter()
            .map(|p| (p.designator.clone(), p.side, p.connected))
            .collect()
    };
    assert_eq!(
        ports(b1),
        [
            ("J1".to_string(), Side::Right, true),
            ("J2".to_string(), Side::Right, false)
        ]
    );
    assert_eq!(
        ports(b2),
        [
            ("P1".to_string(), Side::Left, true),
            ("P2".to_string(), Side::Left, false)
        ]
    );
    // port places: on the edge, one pitch apart, the first half a pitch under the header
    let y0 = HEADER + PORT_PITCH / 2;
    assert_eq!(b1.ports[0].at, [BLOCK_WIDTH, y0]);
    assert_eq!(b1.ports[1].at, [BLOCK_WIDTH, y0 + PORT_PITCH]);
    assert_eq!(b2.ports[0].at, [STEP, y0]);
    assert_eq!(b2.ports[1].at, [STEP, y0 + PORT_PITCH]);
    for (b, c) in [(b1, j1), (b1, j2), (b2, p1), (b2, p2)] {
        let (block, port) = view.port(c).unwrap();
        assert_eq!(block.board, b.board);
        assert_eq!(port.connector, c);
        assert!(block.contains(port.at));
    }
    // the line of the direct connection goes port to port
    assert_eq!(view.links.len(), 1);
    let link = view.link(x).unwrap();
    assert_eq!(link.kind, ConnectionKind::Direct);
    assert_eq!((link.from, link.from_side), (b1.ports[0].at, Side::Right));
    assert_eq!((link.to, link.to_side), (b2.ports[0].at, Some(Side::Left)));
}

#[test]
fn a_block_grows_down_with_the_ports_of_its_fuller_side() {
    let mut s = boards(2);
    for n in 1..=5 {
        s.connector(0, &format!("J{n}"));
        let view = layout(&s.asm);
        let b = &view.blocks[0];
        assert_eq!(b.at, [0, 0]);
        let wanted = MIN_HEIGHT.max(HEADER + n * PORT_PITCH);
        assert_eq!(b.size, [BLOCK_WIDTH, wanted], "{n} ports");
        // every port lies inside the height
        assert!(b.ports.iter().all(|p| p.at[1] < b.at[1] + b.size[1]));
    }
    // ports in designator order: J2 before J10
    s.connector(0, "J10");
    let view = layout(&s.asm);
    let names: Vec<&str> = view.blocks[0]
        .ports
        .iter()
        .map(|p| p.designator.as_str())
        .collect();
    assert_eq!(names, ["J1", "J2", "J3", "J4", "J5", "J10"]);
}

#[test]
fn a_port_faces_its_mate_and_follows_when_the_blocks_swap() {
    let mut s = boards(3);
    let j1 = s.connector(0, "J1");
    let p1 = s.connector(2, "P1");
    let free = s.connector(1, "X1");
    s.direct(j1, p1);
    let side = |s: &Sample, c: OurId| layout(&s.asm).port(c).unwrap().1.side;
    assert_eq!((side(&s, j1), side(&s, p1)), (Side::Right, Side::Left));
    // the middle block has the others' mean centre exactly at its own: right
    assert_eq!(side(&s, free), Side::Right);
    // MB3 moved left of MB1: both ports turn round
    s.place(0, [0, 0]);
    s.place(1, [STEP, 0]);
    s.place(2, [-2 * STEP, 0]);
    assert_eq!((side(&s, j1), side(&s, p1)), (Side::Left, Side::Right));
    // MB2 is now the right-most block: its free port faces the others, to the left
    assert_eq!(side(&s, free), Side::Left);
    // a mate exactly above or below: right on both
    s.place(2, [0, 30 * GRID]);
    assert_eq!((side(&s, j1), side(&s, p1)), (Side::Right, Side::Right));
}

#[test]
fn ports_split_between_the_two_edges_keep_their_own_rows() {
    let mut s = boards(3);
    // MB2 in the middle talks to both neighbours
    let a = s.connector(1, "J1");
    let b = s.connector(1, "J2");
    let c = s.connector(1, "J3");
    let left = s.connector(0, "P1");
    let right1 = s.connector(2, "P1");
    let right2 = s.connector(2, "P2");
    s.direct(a, right1);
    s.direct(b, left);
    s.direct(c, right2);
    let view = layout(&s.asm);
    let mid = view.block(s.boards[1]).unwrap();
    let got: Vec<(&str, Side, i64)> = mid
        .ports
        .iter()
        .map(|p| (p.designator.as_str(), p.side, p.at[1]))
        .collect();
    let y0 = HEADER + PORT_PITCH / 2;
    // left edge first, then the right edge; each edge counts its rows from the top
    assert_eq!(
        got,
        [
            ("J2", Side::Left, y0),
            ("J1", Side::Right, y0),
            ("J3", Side::Right, y0 + PORT_PITCH)
        ]
    );
    assert_eq!(mid.size[1], MIN_HEIGHT);
    assert_eq!(view.links.len(), 3);
}

#[test]
fn a_harness_connection_ends_in_a_stub_on_the_ports_side() {
    let mut s = boards(2);
    let j1 = s.connector(0, "J1");
    let p1 = s.connector(1, "P1");
    let h1 = s.asm.connect_harness(&mut s.ids, j1).unwrap();
    let h2 = s.asm.connect_harness(&mut s.ids, p1).unwrap();
    let view = layout(&s.asm);
    let (_, port1) = view.port(j1).unwrap();
    let (_, port2) = view.port(p1).unwrap();
    assert!(port1.connected && port2.connected);
    // a harness end has no mate: the ports face the other block
    assert_eq!((port1.side, port2.side), (Side::Right, Side::Left));
    let l1 = view.link(h1).unwrap();
    assert_eq!(l1.kind, ConnectionKind::Harness);
    assert_eq!(l1.from, port1.at);
    assert_eq!(l1.to, [port1.at[0] + STUB, port1.at[1]]);
    assert_eq!(l1.to_side, None);
    let l2 = view.link(h2).unwrap();
    assert_eq!(l2.to, [port2.at[0] - STUB, port2.at[1]]);
    // swapped: the ports turn round and both stubs lie between the blocks
    s.place(0, [3 * STEP, 0]);
    s.place(1, [0, 0]);
    let view = layout(&s.asm);
    let (lo, hi) = view.bounds().unwrap();
    assert_eq!(lo, [0, 0]);
    assert_eq!(hi[0], 3 * STEP + BLOCK_WIDTH);
    let stub = view.link(h2).unwrap().to;
    assert_eq!(stub[0], BLOCK_WIDTH + STUB);
}

#[test]
fn a_single_board_and_a_board_joined_to_itself_put_ports_right() {
    let mut s = boards(1);
    let j1 = s.connector(0, "J1");
    let j2 = s.connector(0, "J2");
    let view = layout(&s.asm);
    assert!(view.blocks[0].ports.iter().all(|p| p.side == Side::Right));
    // the menu command may join two connectors of one board (a mezzanine on itself)
    let x = s.direct(j1, j2);
    let view = layout(&s.asm);
    assert!(view.blocks[0]
        .ports
        .iter()
        .all(|p| p.side == Side::Right && p.connected));
    let link = view.link(x).unwrap();
    assert_eq!(link.from_side, Side::Right);
    assert_eq!(link.to_side, Some(Side::Right));
    assert_ne!(link.from, link.to);
}

#[test]
fn the_first_direct_connection_in_id_order_decides_the_side() {
    let mut s = boards(3);
    s.place(0, [0, 0]);
    s.place(1, [-STEP, 0]);
    s.place(2, [STEP, 0]);
    let j1 = s.connector(0, "J1");
    let left = s.connector(1, "P1");
    let right = s.connector(2, "P1");
    // J1 joined to both neighbours (a finding of the check, but a document the view must draw)
    let x1 = s.direct(j1, left);
    let x2 = s.direct(j1, right);
    let first_is_left = x1 < x2;
    let view = layout(&s.asm);
    let side = view.port(j1).unwrap().1.side;
    assert_eq!(side == Side::Left, first_is_left);
    // both lines start at the one port
    assert_eq!(view.link(x1).unwrap().from, view.link(x2).unwrap().from);
    assert_eq!(view.links.len(), 2);
    assert!(view.links[0].connection < view.links[1].connection);
}

#[test]
fn places_at_the_edge_of_the_range_do_not_overflow() {
    let mut s = boards(3);
    let limit = tr_model::assembly::BLOCK_LIMIT;
    s.place(0, [limit, limit]);
    s.place(1, [-limit, -limit]);
    let a = s.connector(0, "J1");
    let b = s.connector(1, "J1");
    let c = s.connector(2, "J1");
    s.direct(a, b);
    s.asm.connect_harness(&mut s.ids, c).unwrap();
    let view = layout(&s.asm);
    assert_eq!(view.block(s.boards[2]).unwrap().at, [limit + STEP, 0]);
    assert!(view.bounds().is_some());
    // even a place the document would refuse gives a view, not a panic
    s.place(2, [i64::MAX, i64::MAX]);
    s.place(1, [i64::MIN, i64::MIN]);
    let view = layout(&s.asm);
    assert_eq!(view.blocks.len(), 3);
    assert!(view.bounds().is_some());
}

#[test]
fn a_port_dropped_on_a_free_port_of_another_board_connects() {
    let mut s = boards(2);
    let j1 = s.connector(0, "J1");
    let j2 = s.connector(0, "J2");
    let p1 = s.connector(1, "P1");
    let p2 = s.connector(1, "P2");
    assert_eq!(port_drop(&s.asm, j1, p1), PortDrop::Connect);
    assert_eq!(port_drop(&s.asm, p1, j1), PortDrop::Connect);
    // the same port: nothing, and nothing said
    assert_eq!(port_drop(&s.asm, j1, j1), PortDrop::Nothing);
    // the same board
    assert_eq!(
        port_drop(&s.asm, j1, j2),
        PortDrop::Refused(
            "MB1:J1 and MB1:J2 are on the same board – use Assembly › Connect Direct".to_string()
        )
    );
    // a port that already has a direct connection, as target and as source
    s.direct(j1, p1);
    assert_eq!(
        port_drop(&s.asm, j2, p1),
        PortDrop::Refused("MB2:P1 is already connected to MB1:J1".to_string())
    );
    assert_eq!(
        port_drop(&s.asm, j1, p2),
        PortDrop::Refused("MB1:J1 is already connected to MB2:P1".to_string())
    );
    // both taken: the target is named
    assert_eq!(
        port_drop(&s.asm, j1, p1),
        PortDrop::Refused("MB2:P1 is already connected to MB1:J1".to_string())
    );
    // the two free ones still connect
    assert_eq!(port_drop(&s.asm, j2, p2), PortDrop::Connect);
    // a harness connection does not take the port
    let mut s = boards(2);
    let j1 = s.connector(0, "J1");
    let p1 = s.connector(1, "P1");
    s.asm.connect_harness(&mut s.ids, j1).unwrap();
    assert_eq!(port_drop(&s.asm, j1, p1), PortDrop::Connect);
    assert_eq!(port_drop(&s.asm, p1, j1), PortDrop::Connect);
    // an ID that is not a connector of this assembly
    assert_eq!(port_drop(&s.asm, j1, s.boards[0]), PortDrop::Nothing);
    assert_eq!(port_drop(&s.asm, s.boards[0], j1), PortDrop::Nothing);
}

/// Every block apart from every other one.
fn no_overlap(view: &tr_model::assembly_view::BlockView) {
    for (i, a) in view.blocks.iter().enumerate() {
        for b in &view.blocks[i + 1..] {
            let apart =
                (0..2).any(|k| a.at[k] + a.size[k] < b.at[k] || b.at[k] + b.size[k] < a.at[k]);
            assert!(apart, "{} and {}", a.designator, b.designator);
        }
    }
}

#[test]
fn many_boards_stand_around_the_one_joined_to_most_others() {
    // MB3 is joined to every other board; MB1 and MB2 are also joined to each other
    let mut s = boards(7);
    let hub: Vec<OurId> = (1..=6).map(|n| s.connector(2, &format!("J{n}"))).collect();
    for (n, board) in [1, 3, 0, 4, 5, 6].into_iter().enumerate() {
        let p = s.connector(board, "P1");
        s.direct(hub[n], p);
    }
    let (a, b) = (s.connector(0, "P2"), s.connector(1, "P2"));
    s.direct(a, b);
    let view = layout(&s.asm);
    no_overlap(&view);
    let at = |i: usize| view.block(s.boards[i]).unwrap().at;
    // three boards on each side; the two joined to each other are on the same one
    assert_eq!(at(2)[0], STEP);
    assert_eq!([at(0)[0], at(1)[0]], [2 * STEP; 2]);
    let left = (0..7).filter(|i| at(*i)[0] == 0).count();
    let right = (0..7).filter(|i| at(*i)[0] == 2 * STEP).count();
    assert_eq!((left, right), (3, 3));
    // on each side the lines of the middle board do not cross: its ports and the blocks are in the same order
    for side in [Side::Left, Side::Right] {
        let mut ends: Vec<(i64, i64)> = view
            .links
            .iter()
            .filter(|l| hub.iter().any(|h| view.port(*h).unwrap().1.at == l.from))
            .filter(|l| l.from_side == side)
            .map(|l| (l.from[1], l.to[1]))
            .collect();
        ends.sort_unstable();
        assert_eq!(ends.len(), 3);
        assert!(ends.windows(2).all(|w| w[0].1 < w[1].1), "{ends:?}");
    }
    assert!(view.blocks.iter().all(|b| !b.placed && b.at[1] % GRID == 0));
    let (lo, _) = view.bounds().unwrap();
    assert_eq!(lo, [0, 0]);
}

#[test]
fn a_chain_of_boards_and_boards_joined_to_nothing_stay_in_one_row() {
    // MB4 – MB2 – MB1 – MB5, and MB3 and MB6 alone
    let mut s = boards(6);
    for (n, (a, b)) in [(3, 1), (1, 0), (0, 4)].into_iter().enumerate() {
        let (x, y) = (
            s.connector(a, &format!("J{n}")),
            s.connector(b, &format!("P{n}")),
        );
        s.direct(x, y);
    }
    let view = layout(&s.asm);
    no_overlap(&view);
    assert!(view.blocks.iter().all(|b| b.at[1] == 0));
    let mut order: Vec<(i64, &str)> = view
        .blocks
        .iter()
        .map(|b| (b.at[0] / STEP, b.designator.as_str()))
        .collect();
    order.sort_unstable();
    let names: Vec<&str> = order.iter().map(|(_, n)| *n).collect();
    let chain = names.iter().take(4).copied().collect::<Vec<_>>();
    assert!(
        chain == ["MB4", "MB2", "MB1", "MB5"] || chain == ["MB5", "MB1", "MB2", "MB4"],
        "{names:?}"
    );
    assert_eq!(names[4..], ["MB3", "MB6"]);
}

#[test]
fn one_stored_place_keeps_the_row_of_the_others() {
    let mut s = boards(5);
    for n in 1..5 {
        let (a, b) = (s.connector(0, &format!("J{n}")), s.connector(n, "P1"));
        s.direct(a, b);
    }
    assert!(layout(&s.asm).blocks.iter().any(|b| b.at[1] != 0));
    s.place(0, [0, 20 * GRID]);
    let view = layout(&s.asm);
    for n in 1..5 {
        let at = view.block(s.boards[n]).unwrap().at;
        assert_eq!(at, [n as i64 * STEP, 0]);
    }
}

/// Plugs a harness entry into `connectors`.
fn harness(s: &mut Sample, connectors: &[OurId]) -> OurId {
    let name = s.asm.next_harness_designator();
    let mut h = HarnessUse::new(&mut s.ids, &name, "cables/A.TrHar");
    for c in connectors {
        let end = our_id::mint(IdKind::HarnessConnector, &mut s.ids);
        h.plug(end, Some(*c));
    }
    let id = h.id();
    s.asm.restore_harness(h).unwrap();
    id
}

#[test]
fn a_harness_joins_the_ports_it_is_plugged_into() {
    let mut s = boards(3);
    let ends = [
        s.connector(0, "J1"),
        s.connector(1, "P1"),
        s.connector(2, "X1"),
    ];
    let free = s.connector(2, "X2");
    let two = harness(&mut s, &ends[..2]);
    let three = harness(&mut s, &ends);
    let one = harness(&mut s, &[free]);
    harness(&mut s, &[]);
    let view = layout(&s.asm);
    assert_eq!(
        view.cables.len(),
        3,
        "the one plugged into nothing is left out"
    );
    let cable = |id| view.cables.iter().find(|c| c.harness == id).unwrap();
    let port = |c| view.port(c).unwrap().1;

    let mut want: Vec<_> = ends[..2]
        .iter()
        .map(|c| (port(*c).at, port(*c).side))
        .collect();
    let mut got = cable(two).ends.clone();
    want.sort_by_key(|e| e.0);
    got.sort_by_key(|e| e.0);
    assert_eq!(got, want);
    // the ports face each other, so the meeting point is half-way between the blocks
    assert_eq!(
        [port(ends[0]).side, port(ends[1]).side],
        [Side::Right, Side::Left]
    );
    assert_eq!(cable(two).hub[0], BLOCK_WIDTH + BLOCK_GAP / 2);
    assert_eq!(cable(three).ends.len(), 3);
    let x2 = port(free);
    assert!(x2.connected);
    let out = if x2.side == Side::Right { STUB } else { -STUB };
    assert_eq!(cable(one).hub, [x2.at[0] + out, x2.at[1]]);
}

#[test]
fn many_boards_joined_by_harnesses_are_arranged_as_with_direct_connections() {
    let sample = |cables: bool| {
        let mut s = boards(5);
        for k in 1..5 {
            let (a, b) = (s.connector(0, &format!("J{k}")), s.connector(k, "P1"));
            if cables {
                harness(&mut s, &[a, b]);
            } else {
                s.direct(a, b);
            }
        }
        let places: Vec<_> = layout(&s.asm).blocks.into_iter().map(|b| b.at).collect();
        places
    };
    assert_eq!(sample(true), sample(false));
}

#[test]
fn a_port_with_a_harness_takes_no_direct_connection() {
    let mut s = boards(2);
    let (j1, p1, p2) = (
        s.connector(0, "J1"),
        s.connector(1, "P1"),
        s.connector(1, "P2"),
    );
    harness(&mut s, &[p1]);
    for (from, onto) in [(j1, p1), (p1, j1)] {
        assert_eq!(
            port_drop(&s.asm, from, onto),
            PortDrop::Refused("harness W1 is plugged into MB2:P1".to_string())
        );
    }
    assert_eq!(port_drop(&s.asm, j1, p2), PortDrop::Connect);
}
