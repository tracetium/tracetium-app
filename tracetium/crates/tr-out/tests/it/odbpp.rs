//! ODB++: the .tgz job is unpacked with Python's standard library and checked record by record against the
//! Gerber + drill set read by gerbonara and against pick_place.csv (tests/odbpp_check.py).
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.
#![cfg(feature = "tgz")]

use std::process::Command;

use tr_out::assembly::{pick_and_place_csv, PnpOptions};
use tr_out::odbpp::{odbpp_tgz, OdbOptions};
use tr_out::silk_clip::ClipOptions;
use tr_out::{fabrication_set_variant, synth::synth_board_variant, FabOptions};

#[test]
fn odbpp_matches_gerber_set() {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let (board, variant) = synth_board_variant(12, 6, 3000);
    check(&board, &variant, "odbpp");
    // every TH pad "remove unused": fewer inner copper features, FIDs must still point at the right ones
    let flagged = tr_out::synth::with_unused_inner_removed(board);
    assert!((1..5).any(|i| !tr_out::unused::removed_on_layer(&flagged, i).is_empty()));
    check(&flagged, &variant, "odbpp_unused");
}

/// Run 23: the ODB++ silkscreen layers follow the clipped Gerber silk when the same clip is asked for, and the
/// check notices a job that is not clipped like the Gerber set (both directions).
#[test]
fn odbpp_silk_clip_matches_clipped_gerber() {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let (board, variant) = synth_board_variant(12, 6, 3000);
    let c = Some(ClipOptions::from_coord(tr_model::units::mm(0.1)));
    let stdout = run(&board, &variant, "odbpp_clip", c, c).expect("clipped job vs clipped Gerber");
    check_fields(&stdout);
    let e = run(&board, &variant, "odbpp_clip_neg1", c, None)
        .expect_err("a silk mismatch must be detected");
    assert!(e.contains("top_overlay vs"), "{e}");
    let e = run(&board, &variant, "odbpp_clip_neg2", None, c)
        .expect_err("a silk mismatch must be detected");
    assert!(e.contains("top_overlay vs"), "{e}");
}

/// Inverted texts (run 24): the document carries the same knock-out boxes (polarity runs) as the Gerber set, with
/// and without the silk clip.
#[test]
fn odbpp_inverted_texts_match_gerber() {
    if !Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let (board, variant) = synth_board_variant(13, 6, 3000);
    let board = with_inverted_texts(board);
    let c = Some(ClipOptions::from_coord(tr_model::units::mm(0.1)));
    let stdout = run(&board, &variant, "odbpp_inv", None, None).expect("inverted texts, no clip");
    check_fields(&stdout);
    let stdout = run(&board, &variant, "odbpp_inv_clip", c, c).expect("inverted texts, clipped");
    check_fields(&stdout);
    let e = run(&board, &variant, "odbpp_inv_neg", c, None)
        .expect_err("a silk mismatch must be detected");
    assert!(e.contains("top_overlay vs"), "{e}");
}

/// The synthetic board plus inverted texts on both silk layers (knock-out boxes: dark box + clear strokes), some
/// over pads so the silk clip cuts them.
fn with_inverted_texts(board: tr_model::Board) -> tr_model::Board {
    use tr_model::{units::mm, Layer, Point, Side};
    let bb = board.outline().bbox();
    let mut b = tr_model::BoardBuilder::from_board(board);
    let (w, h) = ((bb.max.x - bb.min.x) as f64, (bb.max.y - bb.min.y) as f64);
    for k in 0..12 {
        let side = if k % 2 == 0 { Side::Top } else { Side::Bottom };
        let at = Point::new(
            bb.min.x + (w * (0.15 + 0.06 * k as f64)) as i64,
            bb.min.y + (h * (0.2 + 0.05 * k as f64)) as i64,
        );
        let t = b.add_text(Layer::Overlay(side), at, mm(1.5), "INV 42");
        let tm = b.text_mut(t).unwrap();
        tm.stroke_width = mm(0.18);
        tm.rotation = 30.0 * k as f64;
        tm.mirrored = side == Side::Bottom;
        tm.inverted = Some((mm(0.25), mm(0.15)));
    }
    b.build()
}

fn check(board: &tr_model::Board, variant: &tr_out::assembly::Variant, name: &str) {
    let stdout = run(board, variant, name, None, None).expect("check failed");
    check_fields(&stdout);
}

/// Writes the Gerber set (silk clipped with `gerber_clip`) and the document (silk clipped with `doc_clip`) and
/// runs the black-box check; `Err(output)` when it fails.
fn run(
    board: &tr_model::Board,
    variant: &tr_out::assembly::Variant,
    name: &str,
    gerber_clip: Option<ClipOptions>,
    doc_clip: Option<ClipOptions>,
) -> Result<String, String> {
    let (board, variant) = (board, variant);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fab = FabOptions {
        silk_clip: gerber_clip,
    };
    for f in fabrication_set_variant(board, variant, &Default::default(), &fab) {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    std::fs::write(
        dir.join("pick_place.csv"),
        pick_and_place_csv(board, variant, &PnpOptions::default()),
    )
    .unwrap();
    let job = odbpp_tgz(
        board,
        &OdbOptions {
            variant: variant.clone(),
            silk_clip: doc_clip,
            ..Default::default()
        },
    );
    std::fs::write(dir.join(&job.name), &job.bytes).unwrap();
    // the job is origin-relative (datum 0), the Gerber / Excellon reference absolute: the check moves the reference
    // by the board origin into the job's frame
    // inner lands the ODB++ writer leaves out (RefEDA's form, `unused::odb_unconnected_on_layer`) while the Gerber
    // keeps them: "<gerber file> <x nm> <y nm> via|pad", absolute – the check drops exactly these Gerber flashes
    let mut dropped = String::new();
    for i in 0..board.copper_count() {
        for (p, via) in tr_out::unused::odb_unconnected_on_layer(board, i) {
            dropped.push_str(&format!(
                "copper_l{}.gbr {} {} {}\n",
                i + 1,
                p.x,
                p.y,
                if via { "via" } else { "pad" }
            ));
        }
    }
    std::fs::write(dir.join("odb_dropped"), dropped).unwrap();
    let o = board.origin();
    std::fs::write(
        dir.join("origin"),
        format!(
            "{} {}",
            tr_model::units::to_mm(o.x),
            tr_model::units::to_mm(o.y)
        ),
    )
    .unwrap();
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/odbpp_check.py"))
        .arg(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        return Err(format!(
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    eprintln!("{stdout}");
    Ok(stdout)
}

fn check_fields(stdout: &str) {
    let field = |k: &str| -> usize {
        stdout
            .split_whitespace()
            .find_map(|w| w.strip_prefix(k))
            .and_then(|v| v.parse().ok())
            .unwrap()
    };
    assert!(field("layers=") >= 16);
    assert!(field("box_checks=") > 3000);
    assert!(field("pin_checks=") > 500);
    assert!(field("fids=") > 3000);
}
