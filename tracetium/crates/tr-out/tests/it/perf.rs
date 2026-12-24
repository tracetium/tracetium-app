//! Performance budget: full Gerber + drill set, 6-layer synthetic board, 20 000 objects < 1 s (release).
//! Debug builds only check that it runs (budget × 30). Run `cargo test --release --test perf -- --nocapture`.

use std::time::Instant;

use tr_out::{
    fabrication_set,
    synth::{object_count, synth_board},
};

const BUDGET_MS: u128 = 1000;

fn run(objects: usize) -> (u128, usize, usize) {
    let b = synth_board(42, 6, objects);
    let n = object_count(&b);
    let opts = Default::default();
    // Best of 3 to reduce noise from a shared CI machine.
    let mut best = u128::MAX;
    let mut bytes = 0;
    for _ in 0..3 {
        let t = Instant::now();
        let files = fabrication_set(&b, &opts);
        best = best.min(t.elapsed().as_micros());
        bytes = files.iter().map(|f| f.bytes.len()).sum();
    }
    (best, n, bytes)
}

#[test]
fn budget_20k_objects_6_layers() {
    let (us, n, bytes) = run(20_000);
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF fabrication_set: {n} objects, {bytes} bytes, {:.2} ms ({})",
        us as f64 / 1000.0,
        if release { "release" } else { "debug" }
    );
    assert!(n >= 20_000);
    let limit = if release { BUDGET_MS } else { BUDGET_MS * 30 };
    assert!(us / 1000 < limit, "{} ms >= {} ms", us / 1000, limit);
}

#[test]
fn stretch_200k_objects_recorded() {
    if cfg!(debug_assertions) {
        return;
    }
    let (us, n, bytes) = run(200_000);
    eprintln!(
        "PERF stretch: {n} objects, {bytes} bytes, {:.2} ms",
        us as f64 / 1000.0
    );
}

/// Documentation PDF (all layer pages + 2 assembly pages) for the 20k-object board. Budget 1 s release
/// (provisional – no PDF budget in the brief; recorded in REPORT.md).
#[test]
fn pdf_20k_objects_recorded() {
    let b = synth_board(42, 6, 20_000);
    let t = Instant::now();
    let pdf = tr_out::pdf::documentation_pdf(&b);
    let ms = t.elapsed().as_millis();
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF documentation_pdf: {} objects, {} bytes, {ms} ms ({})",
        object_count(&b),
        pdf.len(),
        if release { "release" } else { "debug" }
    );
    assert!(ms < if release { 1000 } else { 30_000 });
    // with the fabrication page and the BOM pages (package variant)
    let (b, v) = tr_out::synth::synth_board_variant(42, 6, 20_000);
    let t = Instant::now();
    let pdf = tr_out::pdf::documentation_pdf_variant(&b, &v);
    let ms = t.elapsed().as_millis();
    eprintln!(
        "PERF documentation_pdf_variant: {} bytes, {ms} ms",
        pdf.len()
    );
    assert!(ms < if release { 1000 } else { 30_000 });
}

/// IPC-2581C document of the 20k-object board. Provisional budget 1 s release (recorded in REPORT.md).
#[test]
fn ipc2581_20k_objects_recorded() {
    let b = synth_board(42, 6, 20_000);
    let v = Default::default();
    let mut best = u128::MAX;
    let mut len = 0;
    for _ in 0..3 {
        let t = Instant::now();
        let d = tr_out::ipc2581::ipc2581(&b, &v, &Default::default());
        best = best.min(t.elapsed().as_micros());
        len = d.bytes.len();
    }
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF ipc2581: {} objects, {len} bytes, {:.2} ms ({})",
        object_count(&b),
        best as f64 / 1000.0,
        if release { "release" } else { "debug" }
    );
    assert!(best / 1000 < if release { 1000 } else { 30_000 });
}

/// ODB++ job (all files, uncompressed tar) of the 20k-object board. Provisional budget 1 s release.
#[test]
fn odbpp_20k_objects_recorded() {
    let b = synth_board(42, 6, 20_000);
    let mut best = u128::MAX;
    let mut len = 0;
    for _ in 0..3 {
        let t = Instant::now();
        let j = tr_out::odbpp::odbpp(&b, &Default::default());
        let tar = tr_out::odbpp::tar(&j.files);
        best = best.min(t.elapsed().as_micros());
        len = tar.len();
    }
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF odbpp (tar): {} objects, {len} bytes, {:.2} ms ({})",
        object_count(&b),
        best as f64 / 1000.0,
        if release { "release" } else { "debug" }
    );
    assert!(best / 1000 < if release { 1000 } else { 30_000 });
}

#[test]
fn output_package_complete() {
    let (b, v) = tr_out::synth::synth_board_variant(8, 6, 3000);
    let files = tr_out::output_package(&b, &v, &Default::default());
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    for n in [
        "copper_l1.gbr",
        "copper_l6.gbr",
        "drill_pth.drl",
        "drill_npth.drl",
        "drill_l1_l2.drl",
        "drillmap.gbr",
        "netlist.ipc",
        "netlist.csv",
        "pick_place.csv",
        "bom.csv",
        "documentation.pdf",
        "ipc2581.xml",
        "fabrication.gbrjob",
        "outputs_report.txt",
    ] {
        assert!(names.contains(&n), "{n} missing in {names:?}");
    }
    let rep = String::from_utf8(
        files
            .iter()
            .find(|f| f.name == "outputs_report.txt")
            .unwrap()
            .bytes
            .clone(),
    )
    .unwrap();
    assert!(!rep.contains("no stroke font"), "{rep}");
    assert!(!rep.contains("ERROR"), "{rep}");
    assert!(files.iter().all(|f| !f.bytes.is_empty()), "no empty files");
}

/// Text-heavy silkscreen: 20 000 texts of 6–8 characters (≈ 400 k strokes) on the top silk. Budget 1 s release
/// (provisional, lane-set; recorded in REPORT.md).
#[test]
fn text_heavy_silk() {
    use tr_model::{units::mm, BoardBuilder, Contour, Layer, Point, Rect, Side};
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(400.0, 400.0),
    )));
    for i in 0..20_000i64 {
        let at = Point::mm((i % 200) as f64 * 2.0, (i / 200) as f64 * 4.0);
        let t = b.add_text(Layer::Overlay(Side::Top), at, mm(0.8), &format!("R{i}_x"));
        b.text_mut(t).unwrap().rotation = (i % 8) as f64 * 45.0;
    }
    let board = b.build();
    let mut best = u128::MAX;
    let mut bytes = 0;
    for _ in 0..3 {
        let t = Instant::now();
        let mut img = tr_out::image::layer_image(&board, tr_out::image::OutLayer::Silk(Side::Top));
        let g = tr_out::gerber::write_gerber(&mut img, &board, &Default::default());
        best = best.min(t.elapsed().as_micros());
        bytes = g.len();
    }
    eprintln!(
        "PERF text_heavy_silk: 20000 texts, {bytes} bytes, {:.2} ms",
        best as f64 / 1000.0
    );
    let limit = if cfg!(debug_assertions) { 30_000 } else { 1000 };
    assert!(best / 1000 < limit);
}

/// Full Gerber + drill set with EVERY through-hole pad flagged `remove_unused_inner` (the connectivity search of
/// `tr_out::unused` on all inner signal layers). Same 1 s budget as the plain set.
#[test]
fn budget_20k_objects_unused_inner_pads() {
    let b = tr_out::synth::with_unused_inner_removed(synth_board(42, 6, 20_000));
    let ths = b.pads().iter().filter(|p| !p.is_smd()).count();
    let removed: usize = (1..5)
        .map(|i| tr_out::unused::removed_on_layer(&b, i).len())
        .sum();
    let opts = Default::default();
    let mut best = u128::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        let files = fabrication_set(&b, &opts);
        best = best.min(t.elapsed().as_micros());
        assert!(!files.is_empty());
    }
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF fabrication_set (all TH pads remove-unused): {} TH pads, {removed} inner lands removed, {:.2} ms",
        ths,
        best as f64 / 1000.0
    );
    assert!(removed > 0);
    let limit = if release { BUDGET_MS } else { BUDGET_MS * 30 };
    assert!(best / 1000 < limit);
}

/// Footprint library from the board + placed-vs-library check of the 20k-object board (run 12). Provisional
/// budget 200 ms release. The synthetic generator gives one generator kind of R0805 a chamfered pin 1 (a second land
/// under the same footprint name), so the only findings are `LandDiffers` on pin 1 of R0805 parts.
#[test]
fn footprint_check_20k_objects_recorded() {
    let b = synth_board(42, 6, 20_000);
    let mut best = u128::MAX;
    let mut findings = 0;
    let mut names = 0;
    let mut odd = 0;
    for _ in 0..3 {
        let t = Instant::now();
        let lib = tr_out::footprint::FootprintLib::from_placed(&b);
        let f = tr_out::footprint::footprint_check(&b, &lib);
        best = best.min(t.elapsed().as_micros());
        findings = f.len();
        names = lib.len();
        odd = f
            .iter()
            .filter(|x| {
                x.footprint != "R0805"
                    || x.diff != (tr_out::footprint::FootprintDiff::LandDiffers { pin: "1".into() })
            })
            .count();
    }
    let release = !cfg!(debug_assertions);
    eprintln!(
        "PERF footprint_check: {} components, {names} footprints, {findings} findings, {:.2} ms ({})",
        b.components().len(),
        best as f64 / 1000.0,
        if release { "release" } else { "debug" }
    );
    assert!(findings > 0);
    assert_eq!(odd, 0, "only the chamfered R0805 pin 1 differs");
    assert!(best / 1000 < if release { 200 } else { 10_000 });
}

/// Run 24: `output_package_with` clips each silk side once and hands the images to the Gerber set, IPC-2581 and
/// ODB++ (it used to clip each side three times). Recorded: the package with the clip vs without it – the extra
/// must stay about one clip (both sides in parallel), well under the three clips it used to be.
#[test]
fn output_package_with_clip_recorded() {
    let release = !cfg!(debug_assertions);
    let (b, v) = tr_out::synth::synth_board_variant(42, 6, 20_000);
    let o = Default::default();
    let fab = tr_out::FabOptions {
        silk_clip: Some(tr_out::silk_clip::ClipOptions::from_coord(
            tr_model::units::mm(0.1),
        )),
    };
    let time = |f: &dyn Fn() -> usize| {
        let mut best = u128::MAX;
        for _ in 0..2 {
            let t = Instant::now();
            assert!(f() > 0);
            best = best.min(t.elapsed().as_millis());
        }
        best
    };
    let plain = time(&|| tr_out::output_package(&b, &v, &o).len());
    let clip = time(&|| tr_out::output_package_with(&b, &v, &o, &fab).len());
    eprintln!(
        "PERF output_package: {plain} ms; with silk clip: {clip} ms (extra {} ms)",
        clip.saturating_sub(plain)
    );
    assert!(clip < if release { 2000 } else { 120_000 }, "{clip} ms");
}

/// 20 000 bookmarks on two levels: the file is written in well under the limit (about 0.1 s in a debug build).
#[test]
fn timing_20k_bookmarks() {
    use tr_out::pdf_outline::Bookmark;
    let tree: Vec<Bookmark> = (0..200)
        .map(|i| Bookmark {
            children: (0..99)
                .map(|k| Bookmark::page(format!("C{i}.{k}"), 0))
                .collect(),
            ..Bookmark::page(format!("S{i}"), 0)
        })
        .collect();
    let t = Instant::now();
    let pdf = tr_out::pdf::write_pdf_bookmarks(&[], "t", &[], &[], &tree);
    let ms = t.elapsed().as_millis();
    eprintln!("PERF 20 000 bookmarks: {} bytes, {ms} ms", pdf.len());
    assert!(ms < 2000, "20 000 bookmarks took {ms} ms");
}
