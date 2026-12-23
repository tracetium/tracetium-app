//! Scaling: the budget operations on the budget board (100 × 100 mm, 2 000
//! pads, 10 000 tracks, 500 vias) and on a 4× board of the same density
//! (200 × 200 mm, 8 000 pads, 40 000 tracks, 2 000 vias, 4× the nets).
//! Whole-board operations must grow about linearly (asserted: ≤ 8× for 4×
//! the objects – quadratic would be 16×); per-edit operations must stay about
//! constant (≤ 3×). Release mode: `cargo test --release --test scaling -- --nocapture`.

use crate::perf;

use std::time::{Duration, Instant};
use tr_geom::board::GeomBoard;
use tr_geom::check::{check_all, CheckOpts};
use tr_geom::drc::check_board;
use tr_geom::model::{from_model, sync, ModelClearance, PourCache};
use tr_geom::pour::{PourOpts, Zone};
use tr_geom::shape::*;
use tr_geom::synth::{generate, GenSpec, Synth};
use tr_geom::tiled::TiledPour;
use tr_model::{BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleKind, Scope};

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

/// Runs per whole-board timing. The ratios compare the fastest run of each board: a median of three let one busy
/// stretch of the shared build machine land on the 4x board only (desktop run 47229152090, Windows: tiled pour 1x
/// 124 ms, 4x 1031 ms = 8.3x; the same commit alone 87 / 342 ms = 3.95x). The limits stay as they are.
const WHOLE_RUNS: usize = 5;

/// The fastest run: other work on the machine only ever adds time.
fn best(v: Vec<Duration>) -> Duration {
    v.into_iter().min().expect("at least one run")
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn board(k: u32) -> Synth {
    let side = if k == 1 { 1 } else { 2 };
    let base = GenSpec::budget();
    let spec = GenSpec {
        size: base.size * side,
        pads: base.pads * k as usize,
        tracks: base.tracks * k as usize,
        vias: base.vias * k as usize,
        nets: base.nets * k,
        ..base
    };
    let s = generate(&spec);
    let mut b = BoardBuilder::from_board(s.board);
    b.add_rule(
        "all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 150 * UM },
    );
    b.add_rule(
        "gnd",
        1,
        Scope::Net("GND".into()),
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    Synth {
        board: b.build(),
        gnd: s.gnd,
    }
}

fn zone(g: &GeomBoard) -> Zone {
    let o = g.outline.inflate(-MM / 2);
    Zone::from_poly(
        &Poly {
            outer: vec![
                o.min,
                Pt::new(o.max.x, o.min.y),
                o.max,
                Pt::new(o.min.x, o.max.y),
            ],
            holes: vec![],
        },
        UM,
    )
}

#[derive(Debug, Default, Clone, Copy)]
struct Times {
    check: Duration,
    pour: Duration,
    repour: Duration,
    index: Duration,
    check_all: Duration,
}

#[allow(clippy::field_reassign_with_default)]
fn measure(k: u32) -> Times {
    let s = board(k);
    let rule = ModelClearance::new(&s.board);
    let mut g = from_model(&s.board);
    let mut t = Times::default();
    // full clearance check (serial)
    t.check = best(
        (0..WHOLE_RUNS)
            .map(|_| {
                let t0 = Instant::now();
                std::hint::black_box(check_board(&g, &rule));
                t0.elapsed()
            })
            .collect(),
    );
    // GND pour of the top layer, tiled (12.5 mm tiles)
    let z = zone(&g);
    let o = PourOpts::default();
    let mut tp = None;
    t.pour = best(
        (0..WHOLE_RUNS)
            .map(|_| {
                let t0 = Instant::now();
                tp = Some(TiledPour::new(
                    &g,
                    0,
                    Some(s.gnd),
                    &z,
                    &rule,
                    &o,
                    12_500 * UM,
                ));
                t0.elapsed()
            })
            .collect(),
    );
    let mut tp = tp.unwrap();
    // per edit: move a top-layer track, sync the index, re-pour the touched tiles
    let mut b = BoardBuilder::from_board(s.board.clone());
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    let d = Point::new(450 * UM, -300 * UM);
    let (mut rep, mut idx) = (Vec::new(), Vec::new());
    for i in 0..25 {
        let id = tracks[(i * 7919 + 13) % tracks.len()];
        let tr = b.track_mut(id).unwrap();
        tr.start = tr.start + d;
        tr.end = tr.end + d;
        let t0 = Instant::now();
        let changed = sync(&mut g, b.board(), id.into());
        idx.push(t0.elapsed());
        tp.update(&g, &rule, &changed);
        rep.push(t0.elapsed());
    }
    t.repour = median(rep);
    t.index = median(idx);
    // check_all with a GND pour on every layer
    let mut b = BoardBuilder::from_board(s.board);
    let size = g.outline.max.x;
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(size - MM / 2, size - MM / 2),
    ));
    for l in 0..4u8 {
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            full.clone(),
            Some(s.gnd),
            PourSettings::default(),
        );
    }
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let opts = CheckOpts::default();
    t.check_all = best(
        (0..WHOLE_RUNS)
            .map(|_| {
                let t0 = Instant::now();
                std::hint::black_box(check_all(&g, b.board(), Some(&cache), &opts));
                t0.elapsed()
            })
            .collect(),
    );
    let mut parts = String::new();
    for (name, o) in [
        (
            "clearance",
            CheckOpts {
                clearance: true,
                ..CheckOpts::none()
            },
        ),
        (
            "edge",
            CheckOpts {
                board_edge: true,
                ..CheckOpts::none()
            },
        ),
        (
            "holes",
            CheckOpts {
                hole_to_hole: true,
                annular_ring: true,
                ..CheckOpts::none()
            },
        ),
        (
            "conn",
            CheckOpts {
                shorts: true,
                opens: true,
                ..CheckOpts::none()
            },
        ),
        (
            "thermals",
            CheckOpts {
                thermals: true,
                ..CheckOpts::none()
            },
        ),
    ] {
        let t0 = Instant::now();
        std::hint::black_box(check_all(&g, b.board(), Some(&cache), &o));
        parts += &format!(" {name} {:.1}", ms(t0.elapsed()));
    }
    println!("SCALING {k}x check_all per kind (ms):{parts}");
    t
}

#[test]
fn timing_whole_board_ops_scale_linearly_edits_stay_constant() {
    let t1 = measure(1);
    let t4 = measure(4);
    let row = |name: &str, a: Duration, b: Duration| {
        let r = b.as_secs_f64() / a.as_secs_f64().max(1e-9);
        println!(
            "SCALING {name}: 1x {:.3} ms, 4x {:.3} ms, ratio {r:.2}",
            ms(a),
            ms(b)
        );
        r
    };
    let rc = row("clearance_check", t1.check, t4.check);
    let rp = row("pour_gnd_top_tiled", t1.pour, t4.pour);
    let ra = row("check_all_4_pours", t1.check_all, t4.check_all);
    let rr = row("repour_per_move", t1.repour, t4.repour);
    let ri = row("index_sync_per_move", t1.index, t4.index);
    assert!(rc <= 8.0, "clearance check grows {rc:.1}x for 4x objects");
    assert!(rp <= 8.0, "pour grows {rp:.1}x for 4x area");
    assert!(ra <= 8.0, "check_all grows {ra:.1}x for 4x objects");
    // per-edit: the touched tiles are the same size; small absolute floor for noise
    assert!(
        rr <= 3.0 || t4.repour < perf::budget(Duration::from_millis(15)),
        "re-pour per move grows {rr:.1}x"
    );
    assert!(
        ri <= 3.0 || t4.index < perf::budget(Duration::from_micros(20)),
        "index sync per move grows {ri:.1}x"
    );
    // the 4x board still inside 4x the budgets
    assert!(t4.check < perf::budget(Duration::from_millis(1200)));
    assert!(t4.pour < perf::budget(Duration::from_millis(2000)));
    assert!(
        t4.repour < perf::budget(Duration::from_millis(50)),
        "re-pour on the 4x board {:?}",
        t4.repour
    );
}
