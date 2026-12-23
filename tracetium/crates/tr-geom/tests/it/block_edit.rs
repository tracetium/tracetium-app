//! Block edits (DESIGN.md §6o, run 26): a selection box over the routed board
//! with GND pours – every component whose origin is inside plus every free
//! track / via whose extent is inside – edited in ONE step before
//! `PourCache::apply` / `OnlineCheck::update`: block move (nudge or long
//! drag), block rotate about the box centre, block flip about the box centre
//! line, block delete. The incremental structures (index, pour tiles,
//! OnlineConn, neck sites, thermals) see tens of changed objects at once;
//! after every edit the live report must equal `check_all`, and a fresh
//! pipeline every few edits.
//!
//! `BLOCK_SEED` / `BLOCK_X` run longer sweeps.

use std::collections::BTreeMap;
use tr_geom::check::{check_all, CheckOpts, Finding, OnlineCheck};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec};
use tr_geom::shape::{MM, NM};
use tr_geom::synth::Rng;
use tr_model::*;

use crate::blocks;
use blocks::{block_edit, select};

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

fn same(got: &[Finding], want: &[Finding], tol: f64) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{} findings vs {}", got.len(), want.len()));
    }
    for (x, y) in got.iter().zip(want) {
        if !(x.kind == y.kind
            && x.layer == y.layer
            && x.objs == y.objs
            && x.required == y.required
            && (x.actual - y.actual).abs() <= tol)
        {
            return Err(format!("{x:?}\nvs {y:?}"));
        }
    }
    Ok(())
}

#[test]
fn block_edits_live_equal_check_all() {
    let seed: u64 = std::env::var("BLOCK_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let x: usize = std::env::var("BLOCK_X")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let mut r = Rng::new(0xB10C + seed);
    let mut edits: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ms: Vec<(f64, usize)> = Vec::new();
    let mut pour_ms: Vec<f64> = Vec::new();
    let mut phases: Vec<tr_geom::check::UpdateTimes> = Vec::new();
    for bi in 0..x {
        let spec = RoutedSpec {
            size: 40 * MM,
            pads: 200,
            seed: 901 + seed + bi as u64,
            ..RoutedSpec::budget()
        };
        let (s, _) = generate_routed(&spec);
        let mut b = BoardBuilder::from_board(s.board);
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let tile = [MM, 5 * MM][r.range(0, 1) as usize];
        let mut cache = PourCache::new(tile);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let opts = CheckOpts {
            parallel: false,
            neck_width: if r.chance(0.5) { 8 * MIL } else { 0 },
            ..CheckOpts::default()
        };
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        let bb = b.board().bbox();
        for step in 0..10 {
            let w = r.range(5 * MM, 15 * MM);
            let h = r.range(5 * MM, 15 * MM);
            let x0 = r.range(bb.min.x, (bb.max.x - w).max(bb.min.x));
            let y0 = r.range(bb.min.y, (bb.max.y - h).max(bb.min.y));
            let rect = Rect::new(Point::new(x0, y0), Point::new(x0 + w, y0 + h));
            let sel = select(b.board(), &rect);
            if sel.len() == 0 {
                continue;
            }
            let c = Point::new(x0 + w / 2, y0 + h / 2);
            let what = block_edit(&mut b, &sel, c, &mut r);
            *edits.entry(what).or_default() += 1;
            let t0 = std::time::Instant::now();
            let applied = cache.apply(&mut g, &mut b, &rule);
            let ta = t0.elapsed().as_secs_f64() * 1e3;
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            ms.push((t0.elapsed().as_secs_f64() * 1e3, sel.len()));
            pour_ms.push(ta);
            phases.push(oc.last_times());
            let want = check_all(&g, b.board(), Some(&cache), &opts);
            if let Err(e) = same(&oc.findings(), &want, 1e-6) {
                panic!(
                    "board {bi} step {step} ({what}, {} objects): online vs check_all: {e}",
                    sel.len()
                );
            }
            if step % 4 == 3 {
                let mut fb = BoardBuilder::from_board(b.board().clone());
                let frule = ModelClearance::new(fb.board());
                let mut fg = from_model(fb.board());
                let mut fc = PourCache::new(tile);
                fc.pour_all(&mut fg, &mut fb, &frule);
                let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                if let Err(e) = same(&want, &fresh, 10.0 * NM as f64) {
                    panic!("board {bi} step {step} ({what}): incremental vs fresh pipeline: {e}");
                }
            }
        }
    }
    let objs: usize = ms.iter().map(|m| m.1).sum();
    let mut t: Vec<f64> = ms.iter().map(|m| m.0).collect();
    t.sort_by(f64::total_cmp);
    let share = pour_ms.iter().sum::<f64>() / ms.iter().map(|m| m.0).sum::<f64>();
    let sum = |f: fn(&tr_geom::check::UpdateTimes) -> f64| phases.iter().map(f).sum::<f64>() / 1e3;
    println!(
        "block edits: live update phases total ms: clearance {:.1}, conn {:.1}, edge {:.1}, holes {:.1}, thermals {:.1}, widths {:.1}, necks {:.1}, plane necks {:.1}, merge {:.1}, rebuild {:.1}",
        sum(|t| t.clearance), sum(|t| t.conn), sum(|t| t.edge), sum(|t| t.holes), sum(|t| t.thermals), sum(|t| t.widths), sum(|t| t.necks), sum(|t| t.plane_necks), sum(|t| t.merge), sum(|t| t.rebuild)
    );
    println!(
        "block edits: index + re-pour share of apply + live update {:.0} %",
        100.0 * share
    );
    println!(
        "block edits {edits:?}, {} objects in {} edits (max {}); apply + live update median {:.2} ms, worst {:.2} ms",
        objs,
        ms.len(),
        ms.iter().map(|m| m.1).max().unwrap_or(0),
        t[t.len() / 2],
        t[t.len() - 1]
    );
    assert!(ms.len() >= 4);
}
