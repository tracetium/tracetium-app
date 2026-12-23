//! Degenerate edits on the routed board (DESIGN.md §6m, run 24): the live
//! report (`OnlineCheck`: clearance, board edge, shorts, opens, thermals,
//! necks) must equal `check_all` after every edit, and a fresh pipeline
//! every few edits, while tracks collapse to zero length or zero width,
//! zero-length tracks and diameter = hole vias land exactly on other nets'
//! pad centres and track ends, track ends snap onto other tracks' ends, and
//! objects are removed – on a realistic board with GND pours, instead of the
//! small random boards of `tests/degenerate_model.rs`.
//!
//! `DEGEN_SEED` / `DEGEN_X` run longer sweeps.

use std::collections::BTreeMap;
use tr_geom::check::{check_all, CheckOpts, Finding, OnlineCheck};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec};
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_model::{BoardBuilder, ObjectId, Point};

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
fn routed_board_degenerate_edits_live_equals_check_all() {
    let seed: u64 = std::env::var("DEGEN_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let x: usize = std::env::var("DEGEN_X")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let mut r = Rng::new(0x20DE + seed);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut edits: BTreeMap<&str, usize> = BTreeMap::new();
    for bi in 0..x {
        let spec = RoutedSpec {
            size: 40 * MM,
            pads: 200,
            seed: 31 + seed + bi as u64,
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
            neck_width: if r.chance(0.5) {
                8 * tr_model::units::UNITS_PER_MIL
            } else {
                0
            },
            ..CheckOpts::default()
        };
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        assert!(
            same(
                &oc.findings(),
                &check_all(&g, b.board(), Some(&cache), &opts),
                1e-6
            )
            .is_ok(),
            "initial"
        );
        for step in 0..30 {
            let bd = b.board();
            let tracks: Vec<_> = bd
                .tracks()
                .iter()
                .map(|t| (t.id, t.start, t.end, t.layer))
                .collect();
            let pads: Vec<_> = bd
                .pads()
                .iter()
                .map(|p| (p.id, p.position, p.net))
                .collect();
            let nets: Vec<_> = bd.nets().iter().map(|n| n.id).collect();
            let net = |r: &mut Rng| {
                if r.chance(0.2) {
                    None
                } else {
                    Some(nets[r.range(0, nets.len() as i64 - 1) as usize])
                }
            };
            let pick = |r: &mut Rng, n: usize| r.range(0, n as i64 - 1) as usize;
            let (tid, ts, te, tl) = tracks[pick(&mut r, tracks.len())];
            let what = match r.range(0, 6) {
                0 => {
                    b.track_mut(tid).unwrap().end = ts;
                    "collapse track"
                }
                1 => {
                    b.track_mut(tid).unwrap().width = 0;
                    "zero-width track"
                }
                2 => {
                    let (_, p, _) = pads[pick(&mut r, pads.len())];
                    let n = net(&mut r);
                    b.add_track(tl, p, p, r.range(4, 12) * tr_model::units::UNITS_PER_MIL, n);
                    "zero-length track on a pad centre"
                }
                3 => {
                    let p = if r.chance(0.5) {
                        te
                    } else {
                        pads[pick(&mut r, pads.len())].1
                    };
                    let h = r.range(2, 4) * MM / 10;
                    let n = net(&mut r);
                    b.add_via(p, h, h, n);
                    "dia = hole via on a track end / pad"
                }
                4 => {
                    let (_, os, oe, _) = tracks[pick(&mut r, tracks.len())];
                    b.track_mut(tid).unwrap().end = if r.chance(0.5) { os } else { oe };
                    "track end onto another track end"
                }
                5 => {
                    b.remove(ObjectId::from(tid));
                    "remove track"
                }
                _ => {
                    b.translate(ObjectId::from(tid), Point::new(1, 0));
                    "move by 1 unit"
                }
            };
            *edits.entry(what).or_default() += 1;
            let applied = cache.apply(&mut g, &mut b, &rule);
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            let want = check_all(&g, b.board(), Some(&cache), &opts);
            if let Err(e) = same(&oc.findings(), &want, 1e-6) {
                panic!("board {bi} step {step} ({what}): online vs check_all: {e}");
            }
            if step % 10 == 9 {
                let mut fb = BoardBuilder::from_board(b.board().clone());
                let frule = ModelClearance::new(fb.board());
                let mut fg = from_model(fb.board());
                let mut fc = PourCache::new(tile);
                fc.pour_all(&mut fg, &mut fb, &frule);
                let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                if let Err(e) = same(&want, &fresh, 10.0 * NM as f64) {
                    panic!("board {bi} step {step} ({what}): incremental vs fresh pipeline: {e}");
                }
                for f in &want {
                    *kinds.entry(format!("{:?}", f.kind)).or_default() += 1;
                }
            }
        }
    }
    println!("routed degenerate edits: {edits:?}; findings (sampled) {kinds:?}");
    assert!(
        kinds.get("Clearance").copied().unwrap_or(0) > 0
            && kinds.get("Short").copied().unwrap_or(0) > 0,
        "{kinds:?}"
    );
}
