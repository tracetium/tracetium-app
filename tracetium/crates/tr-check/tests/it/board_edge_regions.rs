//! Board Outline Clearance measures to the board regions of the file (`BoardRegions`), as RefEDA does, and to the
//! outline only when there are none. Cut-outs are measured as before, with one region and with more.
use crate::common;

use common::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::units::{from_refeda, mil};
use tr_model::{
    ArcEdge, Board, BoardBuilder, Contour, Coord, Layer, PadShape, Point, Rect, RegionKind,
    RuleKind, RuleType, Scope, Shape, Vertex,
};

const LIMIT: Coord = 200 * UM;

fn at(x: Coord, y: Coord) -> Point {
    Point::new(x, y)
}

fn rect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Contour {
    Contour::rect(Rect::new(at(x0, y0), at(x1, y1)))
}

/// A board of 40 x 30 mm with the limit as its only rule.
fn start() -> BoardBuilder {
    let mut b = Board::builder(2, 1600 * UM);
    b.outline(rect(0, 0, 40 * MM, 30 * MM));
    let kind = RuleKind::BoardOutlineClearance { gap: LIMIT };
    b.add_rule("Limit", 1, Scope::All, Scope::All, kind);
    b
}

/// The number of violations of the board edge; the check while editing must find the same as the batch check.
fn found(b: &Board) -> usize {
    let types: BTreeSet<RuleType> = [RuleType::BoardOutlineClearance].into();
    let online = OnlineState::new(b, &types).violations().len();
    let o = BatchOptions {
        types,
        ..BatchOptions::default()
    };
    let batch = run_batch(b, &o, &AtomicBool::new(false), &mut |_| {}).violations;
    assert_eq!(online, batch.len(), "{batch:?}");
    batch.len()
}

/// A round pad of 0.6 mm on the top layer.
fn add_pad(b: &mut BoardBuilder, p: Point) {
    let size = PadShape::round(600 * UM);
    b.add_smd_pad(None, "1", p, Layer::Copper(0), size, None);
}

/// Violations of one such pad at `p` on the board.
fn pad(b: &BoardBuilder, p: Point) -> usize {
    let mut b = BoardBuilder::from_board(b.board().clone());
    add_pad(&mut b, p);
    found(&b.build())
}

/// The distance of the pad from an edge exactly at the limit.
const KEPT: Coord = LIMIT + 300 * UM;

#[test]
fn the_edge_is_the_board_region_not_the_outline() {
    let mut b = start();
    // the outline was made larger by something that left the region behind (measured)
    b.board_regions(vec![rect(0, 0, 30 * MM, 30 * MM)]);
    let y = 15 * MM;
    assert_eq!(pad(&b, at(30 * MM - KEPT, y)), 0, "at the limit");
    let short = |units| pad(&b, at(30 * MM - KEPT + from_refeda(units), y));
    assert_eq!((short(20), short(21)), (0, 1), "the slack as measured");
    assert_eq!(pad(&b, at(35 * MM, y)), 1, "outside the region");
    // an edit of the outline makes it the edge again; the same outline is no edit
    b.outline(rect(0, 0, 40 * MM, 30 * MM));
    assert_eq!(pad(&b, at(35 * MM, y)), 1, "not edited");
    b.outline(rect(0, 0, 41 * MM, 30 * MM));
    assert_eq!(pad(&b, at(35 * MM, y)), 0, "edited");
    assert_eq!(pad(&b, at(41 * MM, y)), 1, "at the new edge");
}

#[test]
fn a_shared_edge_of_two_regions_is_no_board_edge() {
    // split along a slanted line; the corners of the second region are rounded away from it or over it, or lie
    // 0.002 mil away (measured: RefEDA reports nothing there)
    for gap in [-from_refeda(1), 0, from_refeda(1), from_refeda(20)] {
        let left = [
            at(0, 0),
            at(17 * MM, 0),
            at(23 * MM, 30 * MM),
            at(0, 30 * MM),
        ];
        let right = [
            at(17 * MM + gap, 0),
            at(40 * MM, 0),
            at(40 * MM, 30 * MM),
            at(23 * MM + gap, 30 * MM),
        ];
        // the regions of a file run either way round
        let mut reversed = right;
        reversed.reverse();
        for right in [right, reversed] {
            let mut b = start();
            b.board_regions(vec![
                Contour::from_points(left),
                Contour::from_points(right),
            ]);
            assert_eq!(pad(&b, at(20 * MM, 15 * MM)), 0, "on the line, {gap}");
            assert_eq!(pad(&b, at(20 * MM + KEPT / 2, 15 * MM)), 0, "beside it");
            for x in [KEPT, 20 * MM, 40 * MM - KEPT] {
                assert_eq!(pad(&b, at(x, KEPT)), 0, "{x}, at the limit, {gap}");
                assert_eq!(pad(&b, at(x, KEPT - UM)), 1, "{x}, short, {gap}");
            }
            let mut across = BoardBuilder::from_board(b.build());
            let (from, to) = (at(5 * MM, 15 * MM), at(35 * MM, 15 * MM));
            across.add_track(Layer::Copper(0), from, to, 200 * UM, None);
            assert_eq!(found(&across.build()), 0, "a track over the line, {gap}");
        }
    }
}

/// A gap of 1 mil is a board edge for RefEDA (measured), on both sides of it.
#[test]
fn a_gap_of_one_mil_between_two_regions_is_a_board_edge() {
    let (left, right) = (20 * MM, 20 * MM + mil(1.0));
    let mut b = start();
    b.board_regions(vec![
        rect(0, 0, left, 30 * MM),
        rect(right, 0, 40 * MM, 30 * MM),
    ]);
    for (x, rows) in [
        (left - KEPT, 0),
        (left - KEPT + UM, 1),
        (left, 1),
        (right + KEPT - UM, 1),
        (right + KEPT, 0),
    ] {
        assert_eq!(pad(&b, at(x, 15 * MM)), rows, "{x}");
    }
}

#[test]
fn regions_with_an_opening_between_them_and_regions_apart_have_their_own_edges() {
    // four strips around an opening of 10 x 10 mm at (15, 10), and a part of its own at x = 50 mm
    let mut b = start();
    b.board_regions(vec![
        rect(0, 0, 40 * MM, 10 * MM),
        rect(0, 20 * MM, 40 * MM, 30 * MM),
        rect(0, 10 * MM, 15 * MM, 20 * MM),
        rect(25 * MM, 10 * MM, 40 * MM, 20 * MM),
        rect(50 * MM, 0, 60 * MM, 30 * MM),
    ]);
    let y = 15 * MM;
    for (x, rows, what) in [
        (15 * MM - KEPT, 0, "at the limit of the opening"),
        (15 * MM - KEPT + UM, 1, "short of the opening"),
        (20 * MM, 1, "in the opening"),
        (45 * MM, 1, "between the parts"),
        (55 * MM, 0, "on the second part"),
        (
            50 * MM + KEPT - UM,
            1,
            "short of the edge of the second part",
        ),
    ] {
        assert_eq!(pad(&b, at(x, y)), rows, "{what}");
    }
}

#[test]
fn a_cut_out_counts_with_one_region_and_with_two() {
    let halves = [
        rect(0, 0, 20 * MM, 30 * MM),
        rect(20 * MM, 0, 40 * MM, 30 * MM),
    ];
    let whole = [rect(0, 0, 40 * MM, 30 * MM)];
    for regions in [&[][..], &whole, &halves] {
        let mut b = start();
        b.board_regions(regions.to_vec());
        // over the line between the two regions
        let cut = Shape::new(rect(18 * MM, 10 * MM, 22 * MM, 20 * MM));
        b.add_region(Layer::MultiLayer, cut, RegionKind::BoardCutout, None);
        let n = regions.len();
        for (x, rows) in [(18 * MM - KEPT, 0), (18 * MM - KEPT + UM, 1), (20 * MM, 1)] {
            assert_eq!(pad(&b, at(x, 15 * MM)), rows, "{n} regions, x {x}");
        }
    }
}

/// Give the sample board, which has none, one board region record as RefEDA writes it; saving replaces its ring.
fn add_region_record(file: &std::path::Path) {
    let props = b"V7_LAYER=MULTILAYER|KIND=0|ARCRESOLUTION=0.5mil|OBJECTKIND=BoardRegion\0";
    let mut body = vec![0u8; 18];
    body.extend((props.len() as u32).to_le_bytes());
    body.extend(props);
    body.extend(3u32.to_le_bytes());
    for v in [0.0, 0.0, 9e6, 0.0, 0.0, 9e6] {
        body.extend(f64::to_le_bytes(v));
    }
    let mut record = vec![11u8];
    record.extend((body.len() as u32).to_le_bytes());
    record.extend(body);
    let mut c = cfb::open_rw(file).unwrap();
    let mut s = c.create_stream("/BoardRegions/Data").unwrap();
    std::io::Write::write_all(&mut s, &record).unwrap();
    drop(s);
    c.flush().unwrap();
}

/// The stored polygon of a round edge lies outside the arc, so copper at the limit does not become a violation when
/// the board is saved and opened. Inward and outward round corners, both ways round.
#[test]
fn a_round_board_edge_keeps_its_clearance_after_save_and_open() {
    let (r, w, h) = (mil(300.0), mil(1600.0), mil(1200.0));
    let v = |p: Point, arc: Option<(Point, bool)>| Vertex {
        p,
        arc: arc.map(|(center, ccw)| ArcEdge { center, ccw }),
    };
    // the corner at the top right bulges outwards, the one at the bottom right is taken out of the board
    let (out, inward) = (at(w - r, h - r), at(w, 0));
    let there = vec![
        v(at(0, 0), None),
        v(at(w - r, 0), Some((inward, false))),
        v(at(w, r), None),
        v(at(w, h - r), Some((out, true))),
        v(at(w - r, h), None),
        v(at(0, h), None),
    ];
    let back = vec![
        v(at(0, h), None),
        v(at(w - r, h), Some((out, false))),
        v(at(w, h - r), None),
        v(at(w, r), Some((inward, true))),
        v(at(w - r, 0), None),
        v(at(0, 0), None),
    ];
    let dir = std::env::temp_dir().join(format!("tr-edge-regions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Round.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&file).unwrap();
    add_region_record(&file);
    let sample = std::fs::read(&file).unwrap();
    for vertices in [there, back] {
        let (template, _) = read_pcbdoc_bytes("Round", &sample).unwrap();
        let mut b = BoardBuilder::from_board(template);
        b.outline(Contour { vertices });
        let drawn = b.build();
        write_pcbdoc(&drawn, &sample, &file).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        let (stored, _) = read_pcbdoc_bytes("Round", &bytes).unwrap();
        assert_eq!(stored.shape().regions.len(), 1);
        for (board, what) in [(drawn, "drawn"), (stored, "stored")] {
            for (short, rows) in [(0, 0), (20 * UM, 34)] {
                // the shape alone: the parts of the sample are not looked at
                let mut b = start();
                b.outline(board.outline().clone());
                b.board_regions(board.shape().regions.clone());
                for i in 0..17 {
                    let t = (5.0 * i as f64 + 5.0).to_radians();
                    let on = |c: Point, d: Coord, side: f64| {
                        let along = |v: f64| (v * d as f64).round() as Coord;
                        at(c.x + along(side * t.cos()), c.y + along(t.sin()))
                    };
                    add_pad(&mut b, on(out, r - KEPT + short, 1.0));
                    add_pad(&mut b, on(inward, r + KEPT - short, -1.0));
                }
                assert_eq!(found(&b.build()), rows, "{what}, {short} short");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two regions far from the origin are joined like near it: the shared edge is no board edge and the outline, which
/// is larger here, is not measured to. Coordinates up to the range of a file.
#[test]
fn regions_far_from_the_origin_are_joined() {
    for far in [0, 600 * MM, 5000 * MM] {
        for (ox, oy) in [(far, far), (-far, far)] {
            let mut b = start();
            b.outline(rect(ox, oy, ox + 60 * MM, oy + 30 * MM));
            b.board_regions(vec![
                rect(ox, oy, ox + 20 * MM, oy + 30 * MM),
                rect(ox + 20 * MM, oy, ox + 40 * MM, oy + 30 * MM),
            ]);
            for (x, rows, what) in [
                (20 * MM, 0, "on the shared edge"),
                (40 * MM - KEPT, 0, "at the limit"),
                (40 * MM - KEPT + UM, 1, "short"),
                (50 * MM, 1, "beside the regions"),
            ] {
                assert_eq!(pad(&b, at(ox + x, oy + 15 * MM)), rows, "{what}, {ox}");
            }
        }
    }
}

/// A region outside the range of the overlay comes only from a damaged file: the outline is the edge, no panic.
#[test]
fn regions_beyond_every_board_fall_back_to_the_outline() {
    let far = from_refeda(i32::MAX as i64);
    let mut b = start();
    b.board_regions(vec![rect(0, 0, 9 * MM, 9 * MM), rect(-far, -far, far, far)]);
    assert_eq!(pad(&b, at(20 * MM, 15 * MM)), 0);
    assert_eq!(pad(&b, at(40 * MM, 15 * MM)), 1);
}

/// Regions without area cannot be the board: the outline stays the edge, copper beside the board is still reported.
#[test]
fn regions_without_area_leave_the_outline_as_the_edge() {
    let flat = Contour::from_points([at(0, 0), at(9 * MM, 0), at(4 * MM, 0)]);
    let spike = Contour::from_points([at(0, 0), at(9 * MM, 9 * MM), at(0, 0)]);
    let half = rect(0, 0, 20 * MM, 30 * MM);
    for regions in [
        vec![flat.clone()],
        vec![spike.clone()],
        vec![flat.clone(), spike],
        vec![half, flat],
    ] {
        let mut b = start();
        b.board_regions(regions.clone());
        assert_eq!(pad(&b, at(50 * MM, 15 * MM)), 1, "beside it: {regions:?}");
        assert_eq!(pad(&b, at(30 * MM, 15 * MM)), 0, "on it: {regions:?}");
    }
}
