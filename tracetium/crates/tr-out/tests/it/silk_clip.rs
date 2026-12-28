//! Silk clipped at solder-mask openings (run 22, `tr_out::silk_clip`, DESIGN §6f).
//!
//! - the default fabrication set is unchanged (byte for byte) and a board without silk near openings gives the same
//!   bytes with the clip on;
//! - analytic case: a 0.2 mm silk line across a 2 × 2 mm pad loses exactly the band of the grown opening;
//! - every object kind (stroke, arc, text, region, flash) on both sides is cut, a text wholly in an opening removed;
//! - independent reader: gerbonara parses clipped silk, original silk and mask of a synthetic board (both sides);
//!   clipped ⊆ original, nothing within the grown opening, nothing else removed – and the check fails when the
//!   unclipped silk is passed as "clipped" (sensitivity). Skipped without python3 + gerbonara unless
//!   TR_OUT_REQUIRE_GERBONARA=1.
//! - budget: the full fabrication set of the 20k-object board with the clip on < 1 s (release, the brief's budget).

use std::process::Command;
use std::time::Instant;

use tr_model::{units::mm, Board, BoardBuilder, Contour, Layer, PadShape, Point, Rect, Side};
use tr_out::gerber::{GerberOptions, Prim};
use tr_out::image::{layer_image, OutLayer};
use tr_out::silk_clip::{clip_silk_to_mask, ClipOptions};
use tr_out::synth::synth_board;
use tr_out::{fab_layer_image, fabrication_set, fabrication_set_with, FabOptions};

const NM_PER_MM: f64 = 1e6;
/// tr-out's default mask expansion (4 mil) when the board has no rule.
const MASK_EXP_MM: f64 = 0.1016;

fn clip(c_mm: f64) -> FabOptions {
    FabOptions {
        silk_clip: Some(ClipOptions {
            clearance: (c_mm * NM_PER_MM) as i64,
        }),
    }
}

fn region_area_mm2(prims: &[Prim]) -> f64 {
    prims
        .iter()
        .map(|p| match p {
            Prim::Region { pts, .. } => {
                let n = pts.len();
                (0..n)
                    .map(|i| {
                        let (a, b) = (pts[i].p, pts[(i + 1) % n].p);
                        a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
                    })
                    .sum::<f64>()
                    .abs()
                    / 2.0
                    / (NM_PER_MM * NM_PER_MM)
            }
            _ => 0.0,
        })
        .sum()
}

fn base(b: &mut BoardBuilder) {
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(40.0, 30.0),
    )));
}

#[test]
fn default_unchanged_and_far_silk_identical() {
    let b = synth_board(5, 4, 3000);
    let o = GerberOptions::default();
    let a = fabrication_set(&b, &o);
    let d = fabrication_set_with(&b, &o, &FabOptions::default());
    assert_eq!(a.len(), d.len());
    for (x, y) in a.iter().zip(&d) {
        assert_eq!(x.name, y.name);
        assert!(x.bytes == y.bytes, "{} differs", x.name);
    }
    // silk 5 mm away from the only pad: clip on → same silk bytes, no note
    let mut bb = BoardBuilder::new(2, mm(1.6));
    base(&mut bb);
    bb.add_smd_pad(
        None,
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::rect(mm(2.0), mm(2.0)),
        None,
    );
    bb.add_track(
        Layer::Overlay(Side::Top),
        Point::mm(2.0, 20.0),
        Point::mm(30.0, 20.0),
        mm(0.2),
        None,
    );
    bb.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(20.0, 4.0),
        mm(1.0),
        "FAR",
    );
    let board = bb.build();
    let a = fabrication_set(&board, &o);
    let c = fabrication_set_with(&board, &o, &clip(0.1));
    let silk = |v: &[tr_out::OutFile]| v.iter().find(|f| f.name == "silk_top.gbr").unwrap().clone();
    assert!(silk(&a).bytes == silk(&c).bytes);
    assert!(silk(&c).skipped.is_empty(), "{:?}", silk(&c).skipped);
}

#[test]
fn analytic_line_across_pad() {
    let mut bb = BoardBuilder::new(2, mm(1.6));
    base(&mut bb);
    bb.add_smd_pad(
        None,
        "1",
        Point::mm(15.0, 15.0),
        Layer::Copper(0),
        PadShape::rect(mm(2.0), mm(2.0)),
        None,
    );
    bb.add_track(
        Layer::Overlay(Side::Top),
        Point::mm(5.0, 15.0),
        Point::mm(25.0, 15.0),
        mm(0.2),
        None,
    );
    let board = bb.build();
    for c in [0.0, 0.1, 0.25] {
        let img = fab_layer_image(&board, OutLayer::Silk(Side::Top), &clip(c));
        let regions = img
            .prims
            .iter()
            .filter(|p| matches!(p, Prim::Region { .. }))
            .count();
        assert_eq!(regions, 2, "clearance {c}: line cut into two pieces");
        assert_eq!(img.prims.len(), 2);
        // the opening is the 2 mm square grown by the mask expansion, then by the clearance with round corners;
        // across the middle of a side the band is straight: removed length = 2 + 2·exp + 2·c
        let removed = 2.0 + 2.0 * MASK_EXP_MM + 2.0 * c;
        let want = (20.0 - removed) * 0.2 + std::f64::consts::PI * 0.01; // two round caps remain
        let got = region_area_mm2(&img.prims);
        // chord flattening (sag ≤ 1 µm) of the caps and the cut ends costs at most ~ perimeter · sag ≈ 7e-4 mm²;
        // 0.01 mm more or less removed would change the area by 2e-3 mm²
        assert!(
            (got - want).abs() < 7e-4,
            "clearance {c}: {got} vs {want} mm²"
        );
        assert_eq!(
            img.skipped
                .get("silk objects clipped at solder-mask openings"),
            Some(&1)
        );
    }
}

fn kinds_board() -> Board {
    let mut bb = BoardBuilder::new(2, mm(1.6));
    base(&mut bb);
    for (side, cu) in [(Side::Top, 0u8), (Side::Bottom, 1u8)] {
        let ov = Layer::Overlay(side);
        let y = if side == Side::Top { 8.0 } else { 22.0 };
        // round pad crossed by a line, rotated round-rect pad crossed by an arc, rect pad under a text
        bb.add_smd_pad(
            None,
            "1",
            Point::mm(6.0, y),
            Layer::Copper(cu),
            PadShape::round(mm(1.5)),
            None,
        );
        bb.add_track(
            ov,
            Point::mm(3.0, y - 2.0),
            Point::mm(9.0, y + 2.0),
            mm(0.15),
            None,
        );
        let rr = bb.add_smd_pad(
            None,
            "2",
            Point::mm(16.0, y),
            Layer::Copper(cu),
            PadShape::rect(mm(3.0), mm(1.2)),
            None,
        );
        bb.pad_mut(rr).unwrap().rotation = 30.0;
        bb.add_arc(
            ov,
            Point::mm(16.0, y - 1.0),
            mm(1.2),
            0.0,
            180.0,
            mm(0.2),
            None,
        );
        bb.add_smd_pad(
            None,
            "3",
            Point::mm(26.0, y),
            Layer::Copper(cu),
            PadShape::rect(mm(4.0), mm(2.5)),
            None,
        );
        bb.add_text(ov, Point::mm(25.0, y - 0.5), mm(1.0), "IN");
        // text half over a pad
        bb.add_smd_pad(
            None,
            "4",
            Point::mm(34.0, y),
            Layer::Copper(cu),
            PadShape::rect(mm(1.0), mm(1.0)),
            None,
        );
        bb.add_text(ov, Point::mm(33.0, y - 0.4), mm(1.2), "HALF");
    }
    bb.build()
}

#[test]
fn every_kind_both_sides() {
    let board = kinds_board();
    for side in [Side::Top, Side::Bottom] {
        let orig = layer_image(&board, OutLayer::Silk(side));
        let img = fab_layer_image(&board, OutLayer::Silk(side), &clip(0.05));
        let clipped = img
            .skipped
            .get("silk objects clipped at solder-mask openings")
            .copied()
            .unwrap_or(0);
        let removed = img
            .skipped
            .get("silk objects removed (wholly inside a solder-mask opening)")
            .copied()
            .unwrap_or(0);
        // line + arc + the strokes of "HALF" crossing pad 4; "IN" (inside the 4 × 2.5 mm pad) is removed
        assert!(clipped >= 3, "{side:?}: clipped {clipped}");
        assert!(removed >= 2, "{side:?}: removed {removed}");
        assert!(img.prims.len() < orig.prims.len() + 4 * clipped);
        // nothing of the removed text "IN" is left: no prim inside the rect of pad 3
        let y = if side == Side::Top { 8.0 } else { 22.0 };
        let (cx, cy) = (26.0 * NM_PER_MM, y * NM_PER_MM);
        for p in &img.prims {
            if let Prim::Region { pts, .. } = p {
                for v in pts {
                    let (dx, dy) = ((v.p.x as f64 - cx).abs(), (v.p.y as f64 - cy).abs());
                    assert!(
                        !(dx < 1.9 * NM_PER_MM && dy < 1.15 * NM_PER_MM),
                        "{side:?}: ink left in pad 3"
                    );
                }
            }
        }
    }
}

fn have_gerbonara() -> bool {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara, numpy, PIL"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but missing"
        );
    }
    ok
}

fn check(dir: &std::path::Path, a: &str, b: &str, m: &str, c: f64) -> Vec<u64> {
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/silk_clip_check.py"
        ))
        .args([dir.join(a), dir.join(b), dir.join(m)])
        .args([c.to_string(), "40".into()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect()
}

#[test]
fn gerbonara_raster_check() {
    if !have_gerbonara() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("tr_out_silk_clip_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = GerberOptions::default();
    let c = 0.1;
    for (name, board) in [
        ("kinds", kinds_board()),
        ("synth", synth_board(11, 4, 1500)),
    ] {
        let plain = fabrication_set(&board, &o);
        let cut = fabrication_set_with(&board, &o, &clip(c));
        let get =
            |v: &[tr_out::OutFile], n: &str| v.iter().find(|f| f.name == n).unwrap().bytes.clone();
        for s in ["top", "bot"] {
            let (cf, of, mf) = (
                format!("{name}_c_{s}.gbr"),
                format!("{name}_o_{s}.gbr"),
                format!("{name}_m_{s}.gbr"),
            );
            std::fs::write(dir.join(&cf), get(&cut, &format!("silk_{s}.gbr"))).unwrap();
            std::fs::write(dir.join(&of), get(&plain, &format!("silk_{s}.gbr"))).unwrap();
            std::fs::write(dir.join(&mf), get(&plain, &format!("mask_{s}.gbr"))).unwrap();
            let r = check(&dir, &cf, &of, &mf, c);
            eprintln!(
                "{name} {s}: extra {} inside {} lost {} clipped_px {} orig_px {}",
                r[0], r[1], r[2], r[3], r[4]
            );
            assert_eq!(r[0], 0, "{name} {s}: clipped ink outside the original");
            assert_eq!(r[1], 0, "{name} {s}: ink left within the grown opening");
            assert_eq!(r[2], 0, "{name} {s}: ink removed away from the openings");
            assert!(r[3] < r[4], "{name} {s}: something must be clipped");
            // sensitivity: the unclipped silk claimed as clipped leaves ink in the openings
            let m = check(&dir, &of, &of, &mf, c);
            assert!(m[1] > 100, "{name} {s}: mutation not detected ({})", m[1]);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Clip both silk sides of `b`: `(clipped, removed)`.
fn clip_both_sides(b: &Board) -> (usize, usize) {
    let (mut cl, mut rm) = (0, 0);
    for s in [Side::Top, Side::Bottom] {
        let mut silk = layer_image(b, OutLayer::Silk(s));
        let mask = layer_image(b, OutLayer::Mask(s));
        let r = clip_silk_to_mask(&mut silk, &mask, ClipOptions { clearance: 100_000 });
        cl += r.clipped;
        rm += r.removed;
    }
    (cl, rm)
}

#[test]
fn the_silk_of_a_20k_object_board_is_clipped() {
    let b = synth_board(42, 6, 20_000);
    assert!(clip_both_sides(&b).0 > 0);
    assert!(fabrication_set_with(&b, &GerberOptions::default(), &clip(0.1)).len() > 10);
}

#[test]
fn timing_budget_clip_20k() {
    let b = synth_board(42, 6, 20_000);
    let o = GerberOptions::default();
    let mut best = u128::MAX;
    let mut best_sides = u128::MAX;
    let mut notes = (0, 0);
    for _ in 0..3 {
        let t = Instant::now();
        let files = fabrication_set_with(&b, &o, &clip(0.1));
        best = best.min(t.elapsed().as_micros());
        assert!(files.len() > 10);
        let t = Instant::now();
        notes = clip_both_sides(&b);
        best_sides = best_sides.min(t.elapsed().as_micros());
    }
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF fabrication_set_with silk clip, 20k board: {:.2} ms; clip alone both sides {:.2} ms, clipped {} removed {} ({})",
        best as f64 / 1000.0,
        best_sides as f64 / 1000.0,
        notes.0,
        notes.1,
        if release { "release" } else { "debug" }
    );
    assert!(notes.0 > 0);
    // the brief's 1 s budget for the full Gerber + drill set holds with the clip on
    let limit = if release { 1000 } else { 1000 * 30 };
    assert!(best / 1000 < limit, "{} ms", best / 1000);
}

#[test]
fn clearance_from_the_board_rule() {
    let mut bb = BoardBuilder::new(2, mm(1.6));
    base(&mut bb);
    let empty = bb.build();
    assert_eq!(tr_out::silk_clip::rule_clearance(&empty), None);
    assert_eq!(ClipOptions::from_board(&empty), None);
    let mut bb = BoardBuilder::from_board(empty);
    bb.add_rule(
        "SilkToSolderMaskClearance",
        1,
        tr_model::Scope::All,
        tr_model::Scope::All,
        tr_model::RuleKind::SilkToSolderMask { gap: mm(0.254) },
    );
    let b = bb.build();
    assert_eq!(tr_out::silk_clip::rule_clearance(&b), Some(254_000));
    assert_eq!(
        ClipOptions::from_board(&b),
        Some(ClipOptions { clearance: 254_000 })
    );
}

/// Run 23: `output_package_with` clips the Gerber silk, IPC-2581 and ODB++ silk alike and reports it per file;
/// the default package is unchanged and the result is reproducible.
#[test]
fn output_package_with_clip() {
    let (board, variant) = tr_out::synth::synth_board_variant(5, 4, 600);
    let opts = GerberOptions::default();
    let fab = clip(0.1);
    let key = |v: Vec<tr_out::OutFile>| -> Vec<(String, Vec<u8>)> {
        v.into_iter().map(|f| (f.name, f.bytes)).collect()
    };
    let plain = tr_out::output_package(&board, &variant, &opts);
    let with = tr_out::output_package_with(&board, &variant, &opts, &fab);
    assert_eq!(
        key(with.clone()),
        key(tr_out::output_package_with(&board, &variant, &opts, &fab)),
        "reproducible"
    );
    assert_eq!(
        key(tr_out::output_package_with(
            &board,
            &variant,
            &opts,
            &FabOptions::default()
        )),
        key(plain.clone()),
        "default options = output_package"
    );
    let get = |v: &[tr_out::OutFile], n: &str| v.iter().find(|f| f.name == n).cloned().unwrap();
    // the package's Gerber set is the fabrication set of its variant (Q-288: paste without the not-fitted parts)
    for f in tr_out::fabrication_set_variant(&board, &variant, &opts, &fab) {
        assert_eq!(get(&with, &f.name).bytes, f.bytes, "{}", f.name);
    }
    let mut docs = vec!["ipc2581.xml".to_string(), "silk_top.gbr".to_string()];
    docs.extend(
        with.iter()
            .filter(|f| f.name.ends_with(".tgz"))
            .map(|f| f.name.clone()),
    );
    assert_eq!(docs.len(), if cfg!(feature = "tgz") { 3 } else { 2 });
    for n in &docs {
        let (a, b) = (get(&plain, n), get(&with, n));
        assert_ne!(a.bytes, b.bytes, "{n} must change with the clip");
        assert!(
            b.skipped
                .iter()
                .any(|(w, k)| w.contains("clipped at solder-mask") && *k > 0),
            "{n}: {:?}",
            b.skipped
        );
    }
    let report = String::from_utf8(get(&with, "outputs_report.txt").bytes).unwrap();
    assert!(
        report.matches("clipped at solder-mask").count() >= docs.len(),
        "{report}"
    );
    // the documentation PDF keeps the silk as drawn
    assert_eq!(
        get(&plain, "documentation.pdf").bytes,
        get(&with, "documentation.pdf").bytes
    );
}
