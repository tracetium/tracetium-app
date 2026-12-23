//! Custom-pad mask / paste expansion checked through gerbonara's SVG rendering: probes just inside / outside the
//! offset boundary. Positive: exact Minkowski sum = outline flash + edges stroked with a 2e round aperture.
//! Negative (paste shrink): exact erosion by polygon offset (round reflex corners, sharp convex corners, holes grow).
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::process::Command;

use tr_model::{
    units::mm, BoardBuilder, Contour, Expansion, Layer, PadShape, Point, Rect, Shape, Side,
};
use tr_out::gerber::{write_gerber, GerberOptions};
use tr_out::image::{layer_image, OutLayer};

#[test]
fn custom_pad_mask_offset() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(20.0, 20.0),
    )));
    // right triangle (0,0) (4,0) (0,4) around the pad at (10, 10), mask expansion 0.2 mm
    let tri = Contour::from_points([
        Point::mm(0.0, 0.0),
        Point::mm(4.0, 0.0),
        Point::mm(0.0, 4.0),
    ]);
    let p = b.add_smd_pad(
        None,
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::Custom {
            shape: Shape::new(tri),
        },
        None,
    );
    b.pad_mut(p).unwrap().solder_mask = Expansion::Manual(mm(0.2));
    let board = b.build();
    let mut img = layer_image(&board, OutLayer::Mask(Side::Top));
    assert!(img.skipped.is_empty(), "{:?}", img.skipped);
    let lines = img
        .prims
        .iter()
        .filter(|p| matches!(p, tr_out::gerber::Prim::Line { .. }))
        .count();
    assert_eq!(lines, 3);
    let g = write_gerber(&mut img, &board, &GerberOptions::default());

    let s2 = 2f64.sqrt() / 2.0;
    // (x, y, expected): offsets measured perpendicular to the edges, 0.15 mm inside / 0.25 mm outside the
    // 0.2 mm offset boundary; corner (10,10) rounded with r = 0.2 → (−0.13, −0.13) dark (dist 0.184), (−0.16, −0.16) white.
    let probes = [
        (12.0, 9.85, 'b'),
        (12.0, 9.75, 'w'),
        (9.85, 12.0, 'b'),
        (9.75, 12.0, 'w'),
        (12.0 + 0.15 * s2, 12.0 + 0.15 * s2, 'b'),
        (12.0 + 0.25 * s2, 12.0 + 0.25 * s2, 'w'),
        (9.87, 9.87, 'b'),
        (9.84, 9.84, 'w'),
        (11.0, 11.0, 'b'),
    ];
    probe("mask_offset", &g, &probes);
}

fn probe(name: &str, g: &[u8], probes: &[(f64, f64, char)]) {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required"
        );
        return;
    }
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("layer.gbr");
    std::fs::write(&path, g).unwrap();
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/plane_svg_probe.py"
        ))
        .arg(&path)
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

#[test]
fn custom_pad_paste_shrink() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(20.0, 20.0),
    )));
    // L shape (reflex corner at local (1,1)) with a rectangular hole in the horizontal arm; paste −0.1 mm.
    let mut sh = Shape::new(Contour::from_points([
        Point::mm(0.0, 0.0),
        Point::mm(4.0, 0.0),
        Point::mm(4.0, 1.0),
        Point::mm(1.0, 1.0),
        Point::mm(1.0, 4.0),
        Point::mm(0.0, 4.0),
    ]));
    sh.holes.push(Contour::rect(Rect::new(
        Point::mm(2.6, 0.4),
        Point::mm(3.0, 0.6),
    )));
    let p = b.add_smd_pad(
        None,
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::Custom { shape: sh },
        None,
    );
    b.pad_mut(p).unwrap().paste_mask = Expansion::Manual(-mm(0.1));
    let board = b.build();
    let mut img = layer_image(&board, OutLayer::Paste(Side::Top));
    assert!(img.skipped.is_empty(), "{:?}", img.skipped);
    let g = write_gerber(&mut img, &board, &GerberOptions::default());
    let d = 2f64.sqrt() / 2.0;
    // Eroded set: arms shrink to 0.1 … 0.9; reflex corner (11,11) becomes an arc of r = 0.1 (a mitred offset would
    // leave (10.92,10.92) white – it is 0.113 from the corner, so dark here); the hole grows to 12.5…13.1 × 10.3…10.7.
    let probes = [
        (12.0, 10.15, 'b'),
        (12.0, 10.05, 'w'),
        (12.0, 10.85, 'b'),
        (12.0, 10.95, 'w'),
        (10.15, 12.0, 'b'),
        (10.05, 12.0, 'w'),
        (10.95, 12.0, 'w'),
        (13.85, 10.5, 'b'),
        (13.95, 10.5, 'w'),
        (11.0 - 0.113 * d, 11.0 - 0.113 * d, 'b'),
        (11.0 - 0.085 * d, 11.0 - 0.085 * d, 'w'),
        (12.8, 10.25, 'b'),
        (12.8, 10.35, 'w'),
        (12.45, 10.5, 'b'),
        (12.55, 10.5, 'w'),
        (10.15, 10.15, 'b'),
        (10.05, 10.15, 'w'),
    ];
    probe("paste_shrink", &g, &probes);
}
