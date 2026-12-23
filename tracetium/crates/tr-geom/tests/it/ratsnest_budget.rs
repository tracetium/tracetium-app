//! Budgets of the connection lines on an unrouted board of the lane's budget
//! size (4 layers, 100 × 100 mm, 2 000 pads; 400 nets, and the hard case of
//! 4 nets with ~500 pads each): all lines from scratch, and one live step of
//! a 100-pad move (objects translated, connectivity
//! updated, the touched nets re-lined) – the work of one frame while a
//! component is dragged.

use std::collections::BTreeSet;
use std::time::Instant;
use tr_geom::conn::OnlineConn;
use tr_geom::ratsnest::{all_lines, net_lines};
use tr_geom::shape::UM;
use tr_geom::synth::{generate, GenSpec};
use tr_model::NetId;

#[test]
fn timing_full_build_and_live_step_stay_inside_their_budgets() {
    run(400);
    run(4);
}

fn run(nets: u32) {
    // no tracks: the generator's random tracks short most nets together, and shorted nets have no lines
    let s = generate(&GenSpec {
        tracks: 0,
        vias: 0,
        nets,
        ..GenSpec::budget()
    });
    let mut g = s.geom();
    let mut conn = OnlineConn::full(&g);
    let t = Instant::now();
    let lines = all_lines(&g, &conn);
    let full_ms = t.elapsed().as_secs_f64() * 1000.0;
    let n: usize = lines.values().map(|v| v.len()).sum();
    let want: usize = conn.opens().iter().map(|(_, k)| k - 1).sum();
    assert_eq!(n, want);
    assert!(
        n > 500,
        "the budget board must be mostly unrouted ({n} lines)"
    );

    // "a component": the first 100 pads
    let pads: Vec<u64> = s.board.pads().iter().take(100).map(|p| p.id.0).collect();
    let originals: Vec<_> = pads.iter().map(|id| g.get(*id).unwrap().clone()).collect();
    let mut worst = 0.0f64;
    let mut total_touched = 0usize;
    for step in 1..=20i64 {
        let t = Instant::now();
        for o in &originals {
            g.upsert(o.translated(step * 150 * UM, step * 90 * UM));
        }
        let mut nets: BTreeSet<NetId> = conn.update(&g, &pads).into_iter().collect();
        nets.extend(originals.iter().filter_map(|o| o.net));
        let mut k = 0;
        for net in &nets {
            k += net_lines(&g, &conn, *net).len();
        }
        worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
        total_touched += nets.len();
        assert!(k > 0);
    }
    // back to the start: equal to a fresh build
    for o in &originals {
        g.upsert(o.clone());
    }
    conn.update(&g, &pads);
    assert_eq!(all_lines(&g, &conn), all_lines(&g, &OnlineConn::full(&g)));
    println!("ratsnest budget, {nets} nets: {n} lines, full {full_ms:.1} ms, live step worst {worst:.2} ms ({} nets / step)", total_touched / 20);
    if !cfg!(debug_assertions) {
        assert!(
            full_ms < 100.0,
            "all lines took {full_ms:.1} ms (budget 100)"
        );
        assert!(worst < 16.0, "a live step took {worst:.2} ms (budget 16)");
    }
}
