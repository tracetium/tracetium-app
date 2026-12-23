#![allow(clippy::type_complexity)]
//! Unused inner pad shapes: tr-geom (`unused_inner_pads`, the DRC side) and
//! LOUT (`removed_on_layer`, the Gerber side) must strip the same lands
//! (LOUT REPORT: "DRC must use the same rule").

use std::collections::BTreeSet;
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec, Rng};
use tr_model::*;

fn flag(b: &mut BoardBuilder, p: PadId) {
    if let Some(PadStack::Through {
        remove_unused_inner,
        ..
    }) = b.pad_mut(p).map(|p| &mut p.stack)
    {
        *remove_unused_inner = true;
    }
}

fn both(b: &Board) -> (BTreeSet<(u32, u8)>, BTreeSet<(u32, u8)>) {
    let geom: BTreeSet<(u32, u8)> = tr_geom::unused::unused_inner_pads(b)
        .into_iter()
        .map(|(p, l)| (p.0 as u32, l))
        .collect();
    let mut out = BTreeSet::new();
    for i in 1..b.copper_count().saturating_sub(1) {
        for p in tr_out::unused::removed_on_layer(b, i) {
            out.insert((p.0 as u32, i));
        }
    }
    (geom, out)
}

fn diff_text(b: &Board, g: &BTreeSet<(u32, u8)>, o: &BTreeSet<(u32, u8)>) -> String {
    let mut s = String::new();
    for (tag, x, y) in [("tr-geom only", g, o), ("LOUT only", o, g)] {
        for k in x.difference(y).take(8) {
            let p = b.pad(PadId(k.0 as u64)).unwrap();
            s += &format!(
                "  {tag}: pad {} at ({:.4}, {:.4}) mm, L{}\n",
                k.0,
                p.position.x as f64 / MM as f64,
                p.position.y as f64 / MM as f64,
                k.1
            );
        }
    }
    s
}

/// 6 layers, flagged TH pads, inner copper of random nets at random
/// distances from the lands (on a 1 µm grid, plus exact touches).
fn random_board(r: &mut Rng) -> BoardBuilder {
    let mut b = Board::builder(6, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    let nets: Vec<Option<NetId>> = vec![Some(b.net("A")), Some(b.net("B")), Some(b.net("C")), None];
    let mut pads = Vec::new();
    for k in 0..r.range(10, 25) {
        let c = Point::new(r.range(3, 27) * MM, r.range(3, 27) * MM);
        let d = r.range(12, 20) * MM / 10;
        let shape = if r.chance(0.6) {
            PadShape::round(d)
        } else {
            PadShape::rect(d, d * 3 / 4)
        };
        let net = nets[r.range(0, 3) as usize];
        let p = b.add_th_pad(
            None,
            &format!("{k}"),
            c,
            shape,
            Hole::round(d / 2, true),
            net,
        );
        if r.chance(0.8) {
            flag(&mut b, p);
        }
        pads.push((p, c, d, net));
    }
    for &(_, c, d, net) in &pads {
        for _ in 0..r.range(0, 4) {
            let layer = Layer::Copper(r.range(1, 4) as u8);
            let n = if r.chance(0.6) {
                net
            } else {
                nets[r.range(0, 3) as usize]
            };
            let w = r.range(100, 300) * UM;
            // gap between the track edge and the land's circumcircle / edge:
            // exact touch, small gaps, overlap
            let gap = [0, 0, UM, 5 * UM, -50 * UM, 200 * UM][r.range(0, 5) as usize];
            match r.range(0, 3) {
                // (0 ..= 3: track left, track above, via right, fill right)
                0 => {
                    // horizontal track ending left of the land
                    let x = c.x - d / 2 - w / 2 - gap;
                    b.add_track(layer, Point::new(x - 3 * MM, c.y), Point::new(x, c.y), w, n);
                }
                1 => {
                    // vertical track passing above the land
                    let y = c.y + d / 2 + w / 2 + gap;
                    b.add_track(
                        layer,
                        Point::new(c.x - MM, y),
                        Point::new(c.x + MM, y),
                        w,
                        n,
                    );
                }
                2 => {
                    let v = Point::new(c.x + d / 2 + 3 * MM / 10 + gap, c.y);
                    b.add_via(v, 6 * MM / 10, 3 * MM / 10, n);
                }
                _ => {
                    let lo = Point::new(c.x + d / 2 + gap, c.y - MM / 2);
                    b.add_fill(layer, lo, Point::new(lo.x + MM, lo.y + MM), 0.0, n);
                }
            }
        }
    }
    b
}

#[test]
fn random_boards_strip_the_same_lands() {
    let mut r = Rng::new(77);
    let mut failures = String::new();
    let (mut stripped, mut lands) = (0, 0);
    for case in 0..40 {
        let b = random_board(&mut r);
        let (g, o) = both(b.board());
        stripped += g.len();
        lands += b.board().pads().len() * 4;
        if g != o {
            failures += &format!("case {case}:\n{}", diff_text(b.board(), &g, &o));
        }
    }
    eprintln!("random boards: {stripped} of {lands} inner lands stripped by both");
    assert!(stripped > 100);
    assert!(failures.is_empty(), "{failures}");
}

#[test]
fn budget_board_all_th_pads_flagged() {
    let s = generate(&GenSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    let th: Vec<PadId> = b
        .board()
        .pads()
        .iter()
        .filter(|p| p.hole.is_some())
        .map(|p| p.id)
        .collect();
    for p in &th {
        flag(&mut b, *p);
    }
    let (g, o) = both(b.board());
    eprintln!(
        "budget board: {} flagged pads, tr-geom strips {}, LOUT strips {}",
        th.len(),
        g.len(),
        o.len()
    );
    assert!(g == o, "{}", diff_text(b.board(), &g, &o));
}
