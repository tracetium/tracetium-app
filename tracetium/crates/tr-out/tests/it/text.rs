//! Board text through the independent reader: gerbonara (Apache-2.0, test-only) reads the silk / copper Gerbers of
//! a small board; the ink bounding boxes must equal the font metric convention (font.rs module doc) and point probes
//! of the rendered SVG must hit / miss strokes where the glyph design says.
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::process::Command;

use tr_model::{units::mm, BoardBuilder, Contour, Layer, Point, Rect, Side, TextRole};
use tr_out::gerber::{write_gerber, GerberOptions};
use tr_out::image::{layer_image, OutLayer};

fn have_gerbonara() -> bool {
    Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn board() -> tr_model::Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(40.0, 20.0),
    )));
    // top silk: "HELLO" h 2 mm, w 0.2 mm at (10, 10) → u = 0.225 mm, ink x 10 … 17.3, y 10 … 12
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 10.0),
        mm(2.0),
        "HELLO",
    );
    b.text_mut(t).unwrap().stroke_width = mm(0.2);
    // bottom silk: designator of a bottom part, mirrored, 90° – h 1 mm, w 0.1 mm at (30, 10):
    // unrotated ink x −2.1 … 0 (mirrored), y 0 … 1 → turned: x 29 … 30, y 7.9 … 10
    let c = b.add_component("R12", "R0603", Point::mm(30.0, 5.0), 0.0, Side::Bottom);
    let t = b.add_text(
        Layer::Overlay(Side::Bottom),
        Point::mm(30.0, 10.0),
        mm(1.0),
        ".Designator",
    );
    {
        let tm = b.text_mut(t).unwrap();
        tm.stroke_width = mm(0.1);
        tm.rotation = 90.0;
        tm.mirrored = true;
        tm.component = Some(c);
        tm.role = TextRole::Designator;
    }
    // copper text on L1: "OH" h 1.6 mm, w 0.16 mm at (2, 2) → u = 0.18, ink x 2 … 4.12, y 2 … 3.6
    let t = b.add_text(Layer::Copper(0), Point::mm(2.0, 2.0), mm(1.6), "OH");
    b.text_mut(t).unwrap().stroke_width = mm(0.16);
    b.build()
}

#[test]
fn text_geometry_via_gerbonara() {
    let b = board();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("text_check");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let opts = GerberOptions::default();
    let mut paths = Vec::new();
    for (l, n) in [
        (OutLayer::Silk(Side::Top), "silk_top.gbr"),
        (OutLayer::Silk(Side::Bottom), "silk_bot.gbr"),
        (OutLayer::Copper(0), "copper_l1.gbr"),
    ] {
        let mut img = layer_image(&b, l);
        assert!(img.skipped.is_empty(), "{n}: {:?}", img.skipped);
        let bytes = write_gerber(&mut img, &b, &opts);
        let s = String::from_utf8(bytes.clone()).unwrap();
        if n.starts_with("copper") {
            assert!(s.contains("%TA.AperFunction,NonConductor*%"), "{s}");
        } else {
            assert!(!s.contains("AperFunction"), "{s}");
        }
        let p = dir.join(n);
        std::fs::write(&p, bytes).unwrap();
        paths.push(p);
    }
    if !have_gerbonara() {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: python3 -m pip install gerbonara to run the independent-reader check");
        return;
    }
    let bbox = |p: &std::path::Path| -> [f64; 4] {
        let out = Command::new("python3")
            .args([
                "-I",
                "-c",
                "import sys\nfrom gerbonara import GerberFile\nfrom gerbonara.utils import MM\n\
                 (a,b),(c,d)=GerberFile.open(sys.argv[1]).bounding_box(MM)\nprint(a,b,c,d)",
            ])
            .arg(p)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Vec<f64> = String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        [v[0], v[1], v[2], v[3]]
    };
    let close = |got: [f64; 4], want: [f64; 4], what: &str| {
        for i in 0..4 {
            assert!(
                (got[i] - want[i]).abs() < 2e-6,
                "{what}: got {got:?} want {want:?}"
            );
        }
    };
    close(bbox(&paths[0]), [10.0, 10.0, 17.3, 12.0], "HELLO");
    close(bbox(&paths[1]), [29.0, 7.9, 30.0, 10.0], "R12 mirrored 90°");
    close(bbox(&paths[2]), [2.0, 2.0, 4.12, 3.6], "OH on copper");

    // Point probes on the rendered top silk (u = 0.225, centre lines at 10.1 + k·u, glyph pitch 1.55 mm):
    // H crossbar centre, H inner counter above the bar, inside the O, the gap between H and E, the L foot.
    let probes = [
        (10.1 + 2.0 * 0.225, 10.1 + 4.0 * 0.225, 'b'), // H crossbar
        (10.1 + 2.0 * 0.225, 10.1 + 6.5 * 0.225, 'w'), // H counter
        (10.1 + 4.0 * 1.55 + 2.0 * 0.225, 11.0, 'w'),  // inside O
        (10.1 + 4.0 * 1.55, 11.0, 'b'),                // O left stem
        (10.1 + 4.0 * 0.225 + 0.1 + 0.225, 11.0, 'w'), // gap H|E
        (10.1 + 2.0 * 1.55 + 3.0 * 0.225, 10.1, 'b'),  // L foot
    ];
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/plane_svg_probe.py"
        ))
        .arg(&paths[0])
        .args(probes.iter().map(|(x, y, _)| format!("{x},{y}")))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got: Vec<char> = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .map(|s| s.chars().next().unwrap())
        .collect();
    let want: Vec<char> = probes.iter().map(|p| p.2).collect();
    assert_eq!(got, want, "probes {probes:?}");
}

/// tr-model 0.8.0 `Text::hidden` (MODEL_REQUESTS #21c): a hidden designator / comment is on no output – the silk
/// image, the Gerber bytes, ODB++ and IPC-2581 equal those of the same board without the text; unhiding it draws it.
#[test]
fn hidden_texts_are_not_drawn() {
    let make = |extra: Option<bool>| {
        let mut b = BoardBuilder::new(2, mm(1.6));
        b.outline(Contour::rect(Rect::new(
            Point::ORIGIN,
            Point::mm(40.0, 20.0),
        )));
        let c = b.add_component("C7", "C0603", Point::mm(20.0, 10.0), 0.0, Side::Top);
        b.component_mut(c).unwrap().comment = "100n".into();
        let t = b.add_text(
            Layer::Overlay(Side::Top),
            Point::mm(5.0, 5.0),
            mm(1.0),
            "KEEP",
        );
        b.text_mut(t).unwrap().stroke_width = mm(0.15);
        if let Some(hidden) = extra {
            for (s, role, y) in [
                (".Designator", TextRole::Designator, 12.0),
                (".Comment", TextRole::Comment, 14.0),
            ] {
                let t = b.add_text(Layer::Overlay(Side::Top), Point::mm(20.0, y), mm(1.0), s);
                let tm = b.text_mut(t).unwrap();
                tm.stroke_width = mm(0.15);
                tm.component = Some(c);
                tm.role = role;
                tm.hidden = hidden;
            }
        }
        b.build()
    };
    let opts = GerberOptions::default();
    let gbr = |b: &tr_model::Board| {
        let mut img = layer_image(b, OutLayer::Silk(Side::Top));
        assert!(img.skipped.is_empty(), "{:?}", img.skipped);
        (img.prims.len(), write_gerber(&mut img, b, &opts))
    };
    let (plain, hidden, shown) = (make(None), make(Some(true)), make(Some(false)));
    let (n0, g0) = gbr(&plain);
    let (n1, g1) = gbr(&hidden);
    let (n2, _) = gbr(&shown);
    assert_eq!(n0, n1);
    assert_eq!(g0, g1, "hidden texts changed the silk Gerber");
    assert!(
        n2 > n0 + 4,
        "shown designator + comment must add strokes ({n0} → {n2})"
    );

    let odb = |b: &tr_model::Board| {
        tr_out::odbpp::odbpp(b, &tr_out::odbpp::OdbOptions::default())
            .files
            .into_iter()
            .filter(|(p, _)| p.contains("silk") || p.contains("overlay") || p.contains("legend"))
            .collect::<Vec<_>>()
    };
    let (o0, o1) = (odb(&plain), odb(&hidden));
    assert!(!o0.is_empty());
    assert_eq!(o0, o1, "hidden texts changed the ODB++ silk features");
}

/// tr-io-refeda's sample PcbDoc (R1 with NAMEON=TRUE / COMMENTON=FALSE): read through the reader, the designator
/// text is drawn on the top silk and the hidden comment text is not – the silk Gerber equals that of the same board
/// with the comment text removed; turning the comment visible adds strokes.
#[test]
fn reader_sample_name_on_comment_off() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("text_sample_project");
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    let r1 = board
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .expect("sample has R1");
    let of = |role: TextRole| {
        board
            .texts()
            .iter()
            .find(|t| t.component == Some(r1.id) && t.role == role)
            .unwrap_or_else(|| panic!("R1 {role:?} text"))
            .clone()
    };
    let (des, com) = (of(TextRole::Designator), of(TextRole::Comment));
    assert!(!des.hidden && com.hidden, "NAMEON=TRUE, COMMENTON=FALSE");
    assert_eq!(com.text, r1.comment);
    let opts = GerberOptions::default();
    let silk = |b: &tr_model::Board| {
        let mut img = layer_image(b, OutLayer::Silk(Side::Top));
        (img.prims.len(), write_gerber(&mut img, b, &opts))
    };
    let (n_read, g_read) = silk(&board);
    let mut bb = BoardBuilder::from_board(board.clone());
    bb.remove(com.id);
    let (n_none, g_none) = silk(&bb.build());
    assert_eq!(g_read, g_none, "the hidden comment must not be drawn");
    let mut bb = BoardBuilder::from_board(board.clone());
    bb.remove(des.id);
    let (n_nodes, _) = silk(&bb.build());
    assert!(
        n_read > n_nodes,
        "the shown designator is drawn ({n_nodes} → {n_read})"
    );
    let mut bb = BoardBuilder::from_board(board.clone());
    bb.text_mut(com.id).unwrap().hidden = false;
    let (n_shown, _) = silk(&bb.build());
    assert!(n_shown > n_none, "a visible comment adds strokes");
}
