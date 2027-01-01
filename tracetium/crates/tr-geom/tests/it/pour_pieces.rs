//! Connectivity counts the separate pieces of a pour: a pad cut off from the
//! rest of its pour is an open, for the batch build, the graph kept per edit
//! and the connection lines alike.

use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::conn::{touch_on, Connectivity, OnlineConn};
use tr_geom::model::{from_model, gid, FillForm, ModelClearance, PourCache};
use tr_geom::ratsnest::net_lines;
use tr_geom::shape::{MM, UM};
use tr_geom::synth::Rng;
use tr_model::*;

fn p(x: i64, y: i64) -> Point {
    Point::new(x * UM, y * UM)
}

struct Cut {
    b: BoardBuilder,
    gnd: NetId,
    pads: [PadId; 2],
    /// the closed loop of another net around the first pad
    fence: Vec<TrackId>,
}

/// Two GND pads on a GND pour, the first one fenced in by a loop of SIG.
fn fenced() -> Cut {
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(40_000, 30_000)));
    let any = RuleKind::Clearance { gap: 200 * UM };
    b.add_rule("c", 1, Scope::All, Scope::All, any);
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    let top = Layer::Copper(0);
    let pads = [p(10_000, 15_000), p(30_000, 15_000)].map(|c| {
        let s = PadShape::rect(1000 * UM, 1000 * UM);
        b.add_smd_pad(None, "1", c, top, s, Some(gnd))
    });
    let c = [
        (6_000, 11_000),
        (14_000, 11_000),
        (14_000, 19_000),
        (6_000, 19_000),
    ];
    let fence = (0..4)
        .map(|i| {
            let (a, z) = (c[i], c[(i + 1) % 4]);
            b.add_track(top, p(a.0, a.1), p(z.0, z.1), 200 * UM, Some(sig))
        })
        .collect();
    let zone = Contour::rect(Rect::new(p(1_000, 1_000), p(39_000, 29_000)));
    b.add_polygon("G", top, zone, Some(gnd), PourSettings::default());
    Cut {
        b,
        gnd,
        pads,
        fence,
    }
}

fn opens(g: &tr_geom::board::GeomBoard, b: &Board) -> Vec<Vec<u64>> {
    let mut v: Vec<Vec<u64>> = check_all(g, b, None, &CheckOpts::default())
        .into_iter()
        .filter(|f| f.kind == FindingKind::Open)
        .map(|f| f.objs)
        .collect();
    v.sort();
    v
}

#[test]
fn a_pad_cut_off_from_its_pour_is_an_open_and_gets_a_line() {
    for (tile, form) in [
        (100 * MM, FillForm::Tiles),
        (3 * MM, FillForm::Tiles),
        (3 * MM, FillForm::Merged),
    ] {
        let what = format!("tile {tile} {form:?}");
        let Cut {
            mut b,
            gnd,
            pads,
            fence,
        } = fenced();
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::with_form(tile, form);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let both = pads.map(|x| x.0);
        let mut conn = OnlineConn::full(&g);
        // the board as it is held and as it is read back
        for g in [&g, &from_model(b.board())] {
            assert_eq!(Connectivity::build(g).opens(), vec![(gnd, 2)], "{what}");
            assert_eq!(OnlineConn::full(g).opens(), vec![(gnd, 2)], "{what}");
            assert_eq!(opens(g, b.board()), vec![both.to_vec()], "{what}");
        }
        let lines = net_lines(&g, &conn, gnd);
        assert_eq!(lines.len(), 1, "{what}");
        assert_eq!([lines[0].obj_a, lines[0].obj_b], both, "{what}");
        assert!(!conn.connected(both[0]).contains(&both[1]), "{what}");

        // the fence opened: one piece of copper again; closed: two
        let side = b.board().track(fence[0]).unwrap().clone();
        for open in [true, false] {
            let t = b.track_mut(fence[0]).unwrap();
            t.end = if open { p(8_000, 11_000) } else { side.end };
            let applied = cache.apply(&mut g, &mut b, &rule);
            let regions: Vec<_> = cache
                .dirty()
                .iter()
                .map(|(p, r)| (gid(*p), r.clone()))
                .collect();
            conn.update_with_regions(&g, &applied.synced, &regions);
            let want = if open { vec![] } else { vec![(gnd, 2)] };
            assert_eq!(conn.opens(), want, "{what} open {open}");
            assert_eq!(Connectivity::build(&g).opens(), want, "{what} open {open}");
            assert_eq!(net_lines(&g, &conn, gnd).len(), want.len(), "{what}");
            assert_eq!(conn.connected(both[0]).contains(&both[1]), open, "{what}");
        }
    }
}

/// An island that reaches no other copper is dead copper, not an open; a pour
/// that reaches nothing at all is one piece of its net.
#[test]
fn dead_islands_are_no_opens() {
    let Cut {
        mut b, gnd, pads, ..
    } = fenced();
    let id = b.board().polygons().iter().next().unwrap().id;
    let s = &mut b.polygon_mut(id).unwrap().settings;
    s.remove_dead_copper = false;
    let rule = ModelClearance::new(b.board());
    for (gone, want) in [(pads[0], vec![]), (pads[1], vec![])] {
        b.remove(gone);
        let mut g = from_model(b.board());
        PourCache::new(3 * MM).pour_all(&mut g, &mut b, &rule);
        assert!(b.board().polygon(id).unwrap().fill.as_ref().unwrap().len() > 1);
        assert_eq!(Connectivity::build(&g).opens(), want);
        let c = OnlineConn::full(&g);
        assert_eq!(c.opens(), want);
        assert_eq!(c.islands(gnd).map(|v| v.len()), Some(1));
    }
}

/// Pieces of `net` counted without the graph: every piece of the merged fill
/// as an object of its own, joined by the plain touch test over all pairs.
fn pieces_by_hand(b: &Board, net: NetId) -> usize {
    let mut e = BoardBuilder::from_board(b.clone());
    let mut poured = std::collections::BTreeSet::new();
    for q in b.polygons().iter() {
        for sh in q.fill.clone().unwrap_or_default() {
            let r = e.add_region(q.layer, sh, RegionKind::Copper, q.net);
            poured.insert(r.0);
        }
        e.remove(q.id);
    }
    let g = from_model(e.board());
    let ids: Vec<u64> = g.iter().map(|o| o.id).collect();
    let mut group: Vec<usize> = (0..ids.len()).collect();
    for i in 0..ids.len() {
        for j in 0..i {
            if group[i] != group[j] && (0..g.n_layers).any(|l| touch_on(&g, l, ids[i], ids[j])) {
                let (from, to) = (group[i], group[j]);
                group
                    .iter_mut()
                    .filter(|x| **x == from)
                    .for_each(|x| *x = to);
            }
        }
    }
    let mut with_net = std::collections::BTreeSet::new();
    let mut solid = std::collections::BTreeSet::new();
    for (id, k) in ids.iter().zip(&group) {
        if g.get(*id).unwrap().net == Some(net) {
            with_net.insert(*k);
        }
        if !poured.contains(id) {
            solid.insert(*k);
        }
    }
    with_net.intersection(&solid).count()
}

/// Random foreign tracks cut two GND pours into pieces: the graph kept per
/// edit, a fresh one, the batch build and the count by hand agree.
#[test]
fn random_cuts_count_like_the_pieces_taken_one_by_one() {
    let mut split = 0;
    for seed in 1..=6u64 {
        let mut r = Rng::new(seed);
        let mut b = Board::builder(2, 1600 * UM);
        b.outline_rect(Rect::new(p(0, 0), p(30_000, 30_000)));
        let any = RuleKind::Clearance { gap: 200 * UM };
        b.add_rule("c", 1, Scope::All, Scope::All, any);
        let (gnd, sig) = (b.net("GND"), b.net("SIG"));
        // pads and vias in the middle of 5 mm cells, tracks along the cell
        // borders (and two anywhere, for shorts)
        for k in 0..18 {
            let c = p(2_500 + 5_000 * r.range(0, 5), 2_500 + 5_000 * r.range(0, 5));
            if k < 15 {
                let s = PadShape::rect(600 * UM, 600 * UM);
                b.add_smd_pad(None, "1", c, Layer::Copper(k % 2), s, Some(gnd));
            } else {
                b.add_via(c, 600 * UM, 300 * UM, Some(gnd));
            }
        }
        let mut tracks = Vec::new();
        for k in 0..24u8 {
            let (c, lo, hi) = (
                5_000 * r.range(1, 5),
                r.range(0, 9_000),
                r.range(18_000, 30_000),
            );
            let (a, z) = match k {
                0 | 1 => (p(c, lo), p(lo, hi)),
                _ if k % 4 < 2 => (p(c, lo), p(c, hi)),
                _ => (p(lo, c), p(hi, c)),
            };
            tracks.push(b.add_track(Layer::Copper(k % 2), a, z, 200 * UM, Some(sig)));
        }
        for l in 0..2 {
            let zone = Contour::rect(Rect::new(p(1_000, 1_000), p(29_000, 29_000)));
            let set = PourSettings {
                remove_dead_copper: seed % 2 == 0,
                ..PourSettings::default()
            };
            b.add_polygon("G", Layer::Copper(l), zone, Some(gnd), set);
        }
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(if seed < 4 { 4 * MM } else { 50 * MM });
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let mut conn = OnlineConn::full(&g);
        for step in 0..12 {
            let ctx = format!("seed {seed} step {step}");
            let t = b.track_mut(tracks[r.range(0, 23) as usize]).unwrap();
            let d = r.range(-9_000, 9_000);
            t.end = t.end
                + if t.start.x == t.end.x {
                    p(0, d)
                } else {
                    p(d, 0)
                };
            let applied = cache.apply(&mut g, &mut b, &rule);
            let regions: Vec<_> = cache
                .dirty()
                .iter()
                .map(|(p, r)| (gid(*p), r.clone()))
                .collect();
            conn.update_with_regions(&g, &applied.synced, &regions);
            let fresh = OnlineConn::full(&g);
            let batch = Connectivity::build(&g);
            assert_eq!(conn.opens(), fresh.opens(), "{ctx}");
            assert_eq!(conn.islands(gnd), fresh.islands(gnd), "{ctx}");
            assert_eq!(conn.short_pairs(), fresh.short_pairs(), "{ctx}");
            assert_eq!(conn.opens(), batch.opens(), "{ctx}");
            let mut merged = b.clone();
            let mut g2 = from_model(b.board());
            PourCache::with_form(4 * MM, FillForm::Merged).pour_all(&mut g2, &mut merged, &rule);
            let n = conn.islands(gnd).map_or(0, |v| v.len());
            assert_eq!(n, pieces_by_hand(merged.board(), gnd), "{ctx}");
            assert_eq!(OnlineConn::full(&g2).opens(), conn.opens(), "{ctx} merged");
            let read = OnlineConn::full(&from_model(b.board()));
            assert_eq!(read.opens(), conn.opens(), "{ctx} read back");
            split += usize::from(n > 3);
        }
    }
    assert!(split > 20, "the tracks must cut the pours: {split}");
}
