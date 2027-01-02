//! IPC-2581C: black-box structure / reference / geometry check against the Gerber + drill set read by gerbonara
//! (tests/ipc2581_check.py), and optional XSD validation (lxml) when `TR_OUT_IPC2581_XSD` names a local schema.
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use crate::image_compare::{
    every_damage_is_noticed, fill_aperture_damage_is_noticed, intersecting_contour_hole_is_noticed,
    run_check,
};
use std::process::Command;

use tr_out::assembly::{pick_and_place_csv, PnpOptions};
use tr_out::ipc2581::ipc2581;
use tr_out::silk_clip::ClipOptions;
use tr_out::{fabrication_set_variant, synth::synth_board_variant, FabOptions};

fn python_has(module: &str) -> bool {
    Command::new("python3")
        .args(["-I", "-c", &format!("import {module}")])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn ipc2581_matches_gerber_set() {
    if !python_has("gerbonara") {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let (board, variant) = synth_board_variant(11, 6, 3000);
    assert!(!variant.not_fitted.is_empty());
    check(&board, &variant, "ipc2581");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("ipc2581");
    every_damage_is_noticed("ipc2581_check.py", &dir);
    fill_aperture_damage_is_noticed(&dir);
    intersecting_contour_hole_is_noticed(&dir);
    // every TH pad "remove unused": the document must follow the reduced inner copper
    let flagged = tr_out::synth::with_unused_inner_removed(board);
    assert!((1..5).any(|i| !tr_out::unused::removed_on_layer(&flagged, i).is_empty()));
    check(&flagged, &variant, "ipc2581_unused");
}

/// Run 23: the IPC-2581 silk layers follow the clipped Gerber silk when the same clip is asked for, and the check
/// notices a document that is not clipped like the Gerber set (both directions).
#[test]
fn ipc2581_silk_clip_matches_clipped_gerber() {
    if !python_has("gerbonara") {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let (board, variant) = synth_board_variant(11, 6, 3000);
    let c = Some(ClipOptions::from_coord(tr_model::units::mm(0.1)));
    let stdout =
        run(&board, &variant, "ipc2581_clip", c, c).expect("clipped document vs clipped Gerber");
    check_fields(&stdout);
    let e = run(&board, &variant, "ipc2581_clip_neg1", c, None)
        .expect_err("a silk mismatch must be detected");
    assert!(e.contains("Top Overlay vs"), "{e}");
    let e = run(&board, &variant, "ipc2581_clip_neg2", None, c)
        .expect_err("a silk mismatch must be detected");
    assert!(e.contains("Top Overlay vs"), "{e}");
}

/// Inverted texts (run 24): the document carries the same knock-out boxes (polarity runs) as the Gerber set, with
/// and without the silk clip.
#[test]
fn ipc2581_inverted_texts_match_gerber() {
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
    let stdout = run(&board, &variant, "ipc2581_inv", None, None).expect("inverted texts, no clip");
    check_fields(&stdout);
    let stdout = run(&board, &variant, "ipc2581_inv_clip", c, c).expect("inverted texts, clipped");
    check_fields(&stdout);
    let e = run(&board, &variant, "ipc2581_inv_neg", c, None)
        .expect_err("a silk mismatch must be detected");
    assert!(e.contains("Top Overlay vs"), "{e}");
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
    let opts = tr_out::ipc2581::Ipc2581Options {
        silk_clip: doc_clip,
        ..Default::default()
    };
    let doc = ipc2581(board, variant, &opts);
    std::fs::write(dir.join("ipc2581.xml"), &doc.bytes).unwrap();
    let stdout = run_check("ipc2581_check.py", &dir)?;
    eprintln!("{stdout}");
    if let Ok(xsd) = std::env::var("TR_OUT_IPC2581_XSD") {
        xsd_check(&xsd, &dir.join("ipc2581.xml"));
    }
    Ok(stdout)
}

fn check_fields(stdout: &str) {
    assert!(stdout.starts_with("OK layers="));
    let field = |k: &str| -> usize {
        stdout
            .split_whitespace()
            .find_map(|w| w.strip_prefix(k))
            .and_then(|v| v.parse().ok())
            .unwrap()
    };
    assert!(field("pin_checks=") > 500, "package pins must be exercised");
    assert!(
        field("pad_box_checks=") > 3000,
        "pad extents must be exercised"
    );
    assert!(field("objects=") > 5000);
    // pours are compared by area (Gerber: outline with clear holes, document: one contour)
    assert!(field("area_rows=") > 5000);
    // 6 copper, 2 mask, 2 paste, 2 silk layers and 3 drill guides. The older number 17 does not fit the layers the
    // document has: one drill guide per layer pair, plated and unplated holes together, and the outline in `Profile`.
    // The script checks that every drill file and board layer of the Gerber set was compared with a layer.
    assert_eq!(field("layers="), 15);
}

fn xsd_check(xsd: &str, xml: &std::path::Path) {
    {
        let code = "import sys\nfrom lxml import etree\ns=etree.XMLSchema(etree.parse(sys.argv[1]))\n\
                    d=etree.parse(sys.argv[2])\nok=s.validate(d)\nprint(s.error_log)\nsys.exit(0 if ok else 1)";
        let out = Command::new("python3")
            .args(["-I", "-c", code, xsd])
            .arg(xml)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "XSD validation failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
